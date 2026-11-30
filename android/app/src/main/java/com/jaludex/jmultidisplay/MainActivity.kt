package com.jaludex.jmultidisplay

import android.annotation.SuppressLint
import android.app.Activity
import android.graphics.Color
import android.media.MediaCodec
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.TextView
import java.io.BufferedInputStream
import java.io.DataInputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.util.Locale
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.roundToInt

class MainActivity : Activity(), SurfaceHolder.Callback {

    companion object {
        private const val TAG = "jmultidisplay"
        private const val HOST = "127.0.0.1"
        private const val PORT = 27183
        private const val MIME_AVC = "video/avc"
        private const val PING_INTERVAL_NS = 2_000_000_000L
    }

    @Volatile
    private var running = false
    @Volatile
    private var activeSocket: Socket? = null
    private val txQueue = ArrayBlockingQueue<ByteArray>(128)
    private var workerThread: Thread? = null
    private var surfaceWidth = 0
    private var surfaceHeight = 0
    private lateinit var surfaceView: SurfaceView
    private lateinit var statusOverlay: TextView

    @SuppressLint("ClickableViewAccessibility")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        surfaceView = SurfaceView(this).apply {
            holder.addCallback(this@MainActivity)
            setOnTouchListener { view, event -> handleTouch(view, event) }
        }
        statusOverlay = TextView(this).apply {
            text = getString(R.string.status_waiting)
            setTextColor(Color.WHITE)
            setBackgroundColor(0xCC111827.toInt())
            textSize = 16f
            setPadding(36, 20, 36, 20)
        }
        val root = FrameLayout(this).apply {
            addView(
                surfaceView,
                FrameLayout.LayoutParams(
                    FrameLayout.LayoutParams.MATCH_PARENT,
                    FrameLayout.LayoutParams.MATCH_PARENT,
                ),
            )
            addView(
                statusOverlay,
                FrameLayout.LayoutParams(
                    FrameLayout.LayoutParams.WRAP_CONTENT,
                    FrameLayout.LayoutParams.WRAP_CONTENT,
                    Gravity.CENTER,
                ),
            )
        }
        setContentView(root)
        enterFullscreen()
    }

    private fun setOverlayStatus(resId: Int?) {
        runOnUiThread {
            if (resId == null) {
                statusOverlay.visibility = View.GONE
            } else {
                statusOverlay.text = getString(resId)
                statusOverlay.visibility = View.VISIBLE
            }
        }
    }

    private fun enqueueTouchFrame(action: Byte, pointerId: Int, x: Float, y: Float, w: Float, h: Float) {
        if (pointerId !in 0..9) return
        val xNorm = ((x / w) * 65535f).roundToInt().coerceIn(0, 65535)
        val yNorm = ((y / h) * 65535f).roundToInt().coerceIn(0, 65535)
        val frame = Protocol.encodeInputFrame(action, pointerId.toByte(), xNorm, yNorm)
        if (!txQueue.offer(frame)) {
            txQueue.poll()
            txQueue.offer(frame)
        }
    }

    private fun handleTouch(view: View, event: MotionEvent): Boolean {
        val w = view.width.coerceAtLeast(1).toFloat()
        val h = view.height.coerceAtLeast(1).toFloat()
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val idx = event.actionIndex
                enqueueTouchFrame(InputAction.DOWN, event.getPointerId(idx), event.getX(idx), event.getY(idx), w, h)
            }
            MotionEvent.ACTION_MOVE -> {
                for (i in 0 until event.pointerCount) {
                    enqueueTouchFrame(InputAction.MOVE, event.getPointerId(i), event.getX(i), event.getY(i), w, h)
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val idx = event.actionIndex
                enqueueTouchFrame(InputAction.UP, event.getPointerId(idx), event.getX(idx), event.getY(idx), w, h)
            }
            MotionEvent.ACTION_CANCEL -> {
                for (i in 0 until event.pointerCount) {
                    enqueueTouchFrame(InputAction.UP, event.getPointerId(i), event.getX(i), event.getY(i), w, h)
                }
            }
        }
        return true
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) enterFullscreen()
    }

    private fun enterFullscreen() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            @Suppress("DEPRECATION")
            window.setDecorFitsSystemWindows(false)
            window.insetsController?.let { controller ->
                controller.hide(WindowInsets.Type.statusBars() or WindowInsets.Type.navigationBars())
                controller.systemBarsBehavior =
                    WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = (
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                    or View.SYSTEM_UI_FLAG_FULLSCREEN
                    or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                    or View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                    or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                    or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                )
        }
    }

    override fun surfaceCreated(holder: SurfaceHolder) = Unit

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (width <= 0 || height <= 0) return
        if (width != surfaceWidth || height != surfaceHeight || workerThread == null) {
            surfaceWidth = width
            surfaceHeight = height
            startWorker(holder.surface, width, height)
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        stopWorker()
        surfaceWidth = 0
        surfaceHeight = 0
    }

    override fun onDestroy() {
        stopWorker()
        super.onDestroy()
    }

    private fun startWorker(surface: Surface, width: Int, height: Int) {
        stopWorker()
        running = true
        workerThread = Thread({ connectionLoop(surface, width, height) }, "jmd-stream").apply {
            start()
        }
    }

    private fun stopWorker() {
        running = false
        runCatching { activeSocket?.close() }
        activeSocket = null
        txQueue.clear()
        workerThread?.interrupt()
        workerThread?.join(500)
        workerThread = null
    }

    private fun queryDpiAndRefreshMhz(): Pair<Int, Int> {
        val dpi = resources.displayMetrics.densityDpi
        val refreshHz = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            display?.refreshRate ?: 60f
        } else {
            @Suppress("DEPRECATION")
            windowManager.defaultDisplay.refreshRate
        }
        return dpi to (refreshHz * 1000f).roundToInt()
    }

    private fun queryMaxAvcDecoderSize(reqLong: Int): Pair<Int, Int> {
        return runCatching {
            val list = MediaCodecList(MediaCodecList.REGULAR_CODECS)
            var fallback = 0 to 0
            for (info in list.codecInfos) {
                if (info.isEncoder) continue
                if (!info.supportedTypes.any { it.equals(MIME_AVC, ignoreCase = true) }) continue
                val caps = runCatching { info.getCapabilitiesForType(MIME_AVC).videoCapabilities }.getOrNull()
                    ?: continue
                val rawW = caps.supportedWidths.upper
                if (rawW <= 0) continue
                val alignW = caps.widthAlignment.coerceAtLeast(1)
                val targetW = reqLong.coerceIn(caps.supportedWidths.lower, rawW.coerceAtMost(2560))
                val probeW = ((targetW / alignW) * alignW).coerceIn(caps.supportedWidths.lower, rawW)
                val maxH = runCatching { caps.getSupportedHeightsFor(probeW).upper }.getOrDefault(0)
                if (maxH <= 0) continue
                val name = info.name.lowercase(Locale.US)
                val isSoftware = name.startsWith("omx.google.") || name.startsWith("c2.android.")
                if (!isSoftware) {
                    Log.i(TAG, "HW AVC caps (${info.name}): ${probeW}x$maxH (raw=${rawW}x${caps.supportedHeights.upper})")
                    return@runCatching probeW to maxH
                }
                if (fallback.first == 0) fallback = probeW to maxH
            }
            fallback
        }.getOrDefault(0 to 0)
    }

    private fun configureLowLatency(codec: MediaCodec, format: MediaFormat) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
        }
        // Claves específicas de fabricante para reducir el buffering interno del decodificador.
        val name = codec.name.lowercase(Locale.US)
        when {
            name.contains("qcom") || name.contains("qti") ->
                format.setInteger("vendor.qti-ext-dec-low-latency.enable", 1)
            name.contains("mtk") ->
                format.setInteger("vdec-lowlatency", 1)
        }
    }

    private fun connectionLoop(surface: Surface, reqWidth: Int, reqHeight: Int) {
        while (running) {
            var socket: Socket? = null
            var codec: MediaCodec? = null
            var drainThread: Thread? = null
            var txThread: Thread? = null
            val sessionAlive = AtomicBoolean(true)
            try {
                val s = Socket().apply {
                    tcpNoDelay = true
                    connect(InetSocketAddress(HOST, PORT), 2000)
                }
                socket = s
                activeSocket = s
                txQueue.clear()
                Log.i(TAG, "Connected to $HOST:$PORT (surface=${reqWidth}x${reqHeight})")

                val (dpi, refreshMhz) = queryDpiAndRefreshMhz()
                val (maxCodecW, maxCodecH) = queryMaxAvcDecoderSize(maxOf(reqWidth, reqHeight))
                val out = s.getOutputStream()
                setOverlayStatus(R.string.status_connecting)
                Protocol.writeHello(
                    out = out,
                    width = reqWidth,
                    height = reqHeight,
                    dpi = dpi,
                    refreshMhz = refreshMhz,
                    maxCodecW = maxCodecW,
                    maxCodecH = maxCodecH,
                )

                val input = DataInputStream(BufferedInputStream(s.getInputStream(), 256 * 1024))
                var config: ConfigPayload? = null
                while (running && config == null) {
                    val frame = Protocol.readFrame(input)
                    if (frame.type == FrameType.CONFIG) {
                        config = Protocol.decodeConfigPayload(frame.payload)
                    }
                }
                val cfg = config ?: break
                if (cfg.width !in 64..4096 || cfg.height !in 64..4096 || (cfg.rotationDeg != 0 && cfg.rotationDeg != 90)) {
                    throw IllegalArgumentException("Invalid CONFIG: $cfg")
                }

                // Asignar codec antes de configure() para no fugar instancias OMX si falla.
                val decoder = MediaCodec.createDecoderByType(MIME_AVC)
                codec = decoder
                val format = MediaFormat.createVideoFormat(MIME_AVC, cfg.width, cfg.height)
                if (cfg.rotationDeg != 0) {
                    format.setInteger(MediaFormat.KEY_ROTATION, cfg.rotationDeg)
                }
                configureLowLatency(decoder, format)
                decoder.configure(format, surface, null, 0)
                decoder.start()
                setOverlayStatus(null)
                Log.i(
                    TAG,
                    "Decoder started: ${decoder.name} (${cfg.width}x${cfg.height}, rot=${cfg.rotationDeg})",
                )

                drainThread = Thread({
                    val bufInfo = MediaCodec.BufferInfo()
                    while (running && sessionAlive.get()) {
                        try {
                            val outIdx = decoder.dequeueOutputBuffer(bufInfo, 10_000)
                            if (outIdx >= 0) {
                                // El pts del host no usa el reloj de Android: renderizar ya.
                                decoder.releaseOutputBuffer(outIdx, System.nanoTime())
                            }
                        } catch (_: IllegalStateException) {
                            break
                        }
                    }
                }, "jmd-drain").apply { start() }

                txThread = Thread({
                    var lastPingNs = 0L
                    while (running && sessionAlive.get()) {
                        try {
                            val nowNs = System.nanoTime()
                            if (nowNs - lastPingNs >= PING_INTERVAL_NS) {
                                Protocol.writePing(out, nowNs / 1000L)
                                lastPingNs = nowNs
                            }
                            val pkt = txQueue.poll(100, TimeUnit.MILLISECONDS)
                            if (pkt != null) {
                                out.write(pkt)
                                out.flush()
                            }
                        } catch (_: Exception) {
                            break
                        }
                    }
                }, "jmd-tx").apply { start() }

                while (running) {
                    val frame = Protocol.readFrame(input)
                    when (frame.type) {
                        FrameType.PONG -> {
                            val rttMs = (System.nanoTime() / 1000L - frame.ptsUs) / 1000.0
                            Log.i(TAG, String.format(Locale.US, "PING RTT: %.2f ms", rttMs))
                        }
                        FrameType.VIDEO -> {
                            if (frame.payload.isEmpty()) continue
                            val inIdx = decoder.dequeueInputBuffer(10_000)
                            if (inIdx < 0) continue
                            val inBuf = decoder.getInputBuffer(inIdx) ?: continue
                            inBuf.clear()
                            if (frame.payload.size > inBuf.capacity()) {
                                Log.w(TAG, "Dropping oversized AU: ${frame.payload.size} > ${inBuf.capacity()}")
                                decoder.queueInputBuffer(inIdx, 0, 0, frame.ptsUs, 0)
                                continue
                            }
                            inBuf.put(frame.payload)
                            decoder.queueInputBuffer(inIdx, 0, frame.payload.size, frame.ptsUs, 0)
                        }
                    }
                }
            } catch (e: Exception) {
                if (running) {
                    Log.w(TAG, "Stream session ended: ${e.message}")
                }
            } finally {
                sessionAlive.set(false)
                setOverlayStatus(R.string.status_waiting)
                txThread?.interrupt()
                drainThread?.interrupt()
                runCatching { codec?.stop() }
                runCatching { codec?.release() }
                runCatching { socket?.close() }
                if (activeSocket === socket) activeSocket = null
                txThread?.join(200)
                drainThread?.join(200)
            }

            if (running) {
                try {
                    Thread.sleep(500)
                } catch (_: InterruptedException) {
                    break
                }
            }
        }
    }
}
