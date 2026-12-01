package com.jaludex.jmultidisplay

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.media.MediaCodec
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
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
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
        private const val PING_INTERVAL_NS = 2_000_000_000L
    }

    @Volatile
    private var running = false
    @Volatile
    private var activeSocket: Socket? = null
    @Volatile
    private var settings = AppSettings()
    private val txQueue = ArrayBlockingQueue<ByteArray>(128)
    private var workerThread: Thread? = null
    private var activeSurface: Surface? = null
    private var surfaceWidth = 0
    private var surfaceHeight = 0
    private lateinit var surfaceView: SurfaceView
    private lateinit var overlayBox: LinearLayout
    private lateinit var statusOverlay: TextView
    private lateinit var targetOverlay: TextView

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).roundToInt()

    @SuppressLint("ClickableViewAccessibility")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        settings = AppPrefs.load(this)
        applyKeepScreenOn(settings.keepScreenOn)

        surfaceView = SurfaceView(this).apply {
            holder.addCallback(this@MainActivity)
            setOnTouchListener { view, event -> handleTouch(view, event) }
        }
        val titleView = TextView(this).apply {
            text = getString(R.string.app_name)
            setTextColor(0xFFF8FAFC.toInt())
            textSize = 20f
            setTypeface(typeface, Typeface.BOLD)
        }
        statusOverlay = TextView(this).apply {
            text = getString(R.string.status_waiting)
            setTextColor(0xFFE2E8F0.toInt())
            textSize = 14f
            gravity = Gravity.CENTER_HORIZONTAL
        }
        targetOverlay = TextView(this).apply {
            text = "${settings.host}:${settings.port}"
            setTextColor(0xFF94A3B8.toInt())
            textSize = 12f
        }
        val settingsBtn = Button(this).apply {
            text = getString(R.string.btn_settings)
            setTextColor(Color.WHITE)
            isAllCaps = false
            background = GradientDrawable().apply {
                setColor(0xFF2563EB.toInt())
                cornerRadius = dp(10).toFloat()
            }
            setPadding(dp(20), dp(10), dp(20), dp(10))
            setOnClickListener {
                startActivity(Intent(this@MainActivity, SettingsActivity::class.java))
            }
        }
        overlayBox = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            background = GradientDrawable().apply {
                setColor(0xD9111827.toInt())
                cornerRadius = dp(16).toFloat()
                setStroke(dp(1), 0xFF334155.toInt())
            }
            setPadding(dp(28), dp(22), dp(28), dp(22))
            addView(titleView)
            addView(
                statusOverlay,
                LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                ).apply { topMargin = dp(6) },
            )
            addView(
                targetOverlay,
                LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                ).apply { topMargin = dp(4) },
            )
            addView(
                settingsBtn,
                LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                ).apply { topMargin = dp(14) },
            )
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
                overlayBox,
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

    override fun onResume() {
        super.onResume()
        val updated = AppPrefs.load(this)
        val connChanged = updated.host != settings.host ||
            updated.port != settings.port ||
            updated.allowHevc != settings.allowHevc
        settings = updated
        targetOverlay.text = "${updated.host}:${updated.port}"
        applyKeepScreenOn(updated.keepScreenOn)
        val surf = activeSurface
        if (connChanged && surf != null && surfaceWidth > 0 && surfaceHeight > 0) {
            startWorker(surf, surfaceWidth, surfaceHeight)
        }
    }

    private fun applyKeepScreenOn(enable: Boolean) {
        if (enable) {
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    private fun setOverlayStatus(resId: Int?) {
        runOnUiThread {
            if (resId == null) {
                overlayBox.visibility = View.GONE
            } else {
                statusOverlay.text = getString(resId)
                overlayBox.visibility = View.VISIBLE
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
        activeSurface = holder.surface
        if (width != surfaceWidth || height != surfaceHeight || workerThread == null) {
            surfaceWidth = width
            surfaceHeight = height
            startWorker(holder.surface, width, height)
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        stopWorker()
        activeSurface = null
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
            val cfgPrefs = settings
            var socket: Socket? = null
            var codec: MediaCodec? = null
            var drainThread: Thread? = null
            var txThread: Thread? = null
            val sessionAlive = AtomicBoolean(true)
            try {
                val s = Socket().apply {
                    tcpNoDelay = true
                    connect(InetSocketAddress(cfgPrefs.host, cfgPrefs.port), 2000)
                }
                socket = s
                activeSocket = s
                txQueue.clear()
                Log.i(TAG, "Connected to ${cfgPrefs.host}:${cfgPrefs.port} (surface=${reqWidth}x${reqHeight})")

                val (dpi, refreshMhz) = queryDpiAndRefreshMhz()
                val reqLong = maxOf(reqWidth, reqHeight)
                val avcCaps = AppPrefs.queryHwDecoderCaps(AppPrefs.MIME_AVC, reqLong)
                val hevcCaps = AppPrefs.queryHwDecoderCaps(AppPrefs.MIME_HEVC, reqLong)
                val hevcEnabled = cfgPrefs.allowHevc && hevcCaps != null
                val codecFlags = Protocol.CODEC_FLAG_H264 or if (hevcEnabled) Protocol.CODEC_FLAG_HEVC else 0
                val maxCodecW = avcCaps?.maxWidth ?: hevcCaps?.maxWidth ?: 0
                val maxCodecH = avcCaps?.maxHeight ?: hevcCaps?.maxHeight ?: 0
                if (avcCaps != null) {
                    Log.i(TAG, "HW AVC caps (${avcCaps.codecName}): ${avcCaps.maxWidth}x${avcCaps.maxHeight}")
                }
                if (hevcCaps != null) {
                    Log.i(TAG, "HW HEVC caps (${hevcCaps.codecName}): ${hevcCaps.maxWidth}x${hevcCaps.maxHeight}")
                }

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
                    codecFlags = codecFlags,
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

                val mime = if (cfg.codec == VideoCodec.HEVC) AppPrefs.MIME_HEVC else AppPrefs.MIME_AVC
                // Asignar codec antes de configure() para no fugar instancias OMX si falla.
                val decoder = MediaCodec.createDecoderByType(mime)
                codec = decoder
                val format = MediaFormat.createVideoFormat(mime, cfg.width, cfg.height)
                if (cfg.rotationDeg != 0) {
                    format.setInteger(MediaFormat.KEY_ROTATION, cfg.rotationDeg)
                }
                configureLowLatency(decoder, format)
                decoder.configure(format, surface, null, 0)
                decoder.start()
                setOverlayStatus(null)
                Log.i(
                    TAG,
                    "Decoder started: ${decoder.name} (${cfg.width}x${cfg.height}, rot=${cfg.rotationDeg}, mime=$mime)",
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
