package com.jaludex.jmultidisplay

import android.app.Activity
import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.util.DisplayMetrics
import android.util.Log
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import java.io.BufferedInputStream
import java.io.DataInputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.roundToInt

class MainActivity : Activity(), SurfaceHolder.Callback {

    companion object {
        private const val TAG = "jmultidisplay"
        private const val HOST = "127.0.0.1"
        private const val PORT = 27183
        private const val MIME_AVC = "video/avc"
    }

    @Volatile
    private var running = false
    private var workerThread: Thread? = null
    private lateinit var surfaceView: SurfaceView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        surfaceView = SurfaceView(this).apply {
            holder.addCallback(this@MainActivity)
        }
        setContentView(surfaceView)
        enterFullscreen()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) enterFullscreen()
    }

    private fun enterFullscreen() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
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

    override fun surfaceCreated(holder: SurfaceHolder) {
        startWorker(holder.surface)
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        stopWorker()
    }

    override fun onDestroy() {
        stopWorker()
        super.onDestroy()
    }

    private fun startWorker(surface: Surface) {
        stopWorker()
        running = true
        workerThread = Thread({ connectionLoop(surface) }, "jmd-stream").apply { start() }
    }

    private fun stopWorker() {
        running = false
        workerThread?.interrupt()
        workerThread = null
    }

    private fun queryDisplayInfo(): IntArray {
        val dpi = resources.displayMetrics.densityDpi
        val refreshHz = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            display?.refreshRate ?: 60f
        } else {
            @Suppress("DEPRECATION")
            windowManager.defaultDisplay.refreshRate
        }
        val (width, height) = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val bounds = windowManager.currentWindowMetrics.bounds
            bounds.width() to bounds.height()
        } else {
            val dm = DisplayMetrics()
            @Suppress("DEPRECATION")
            windowManager.defaultDisplay.getRealMetrics(dm)
            dm.widthPixels to dm.heightPixels
        }
        return intArrayOf(width, height, dpi, (refreshHz * 1000f).roundToInt())
    }

    private fun configureLowLatency(codec: MediaCodec, format: MediaFormat) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
        }
        // Claves específicas de fabricante para reducir el buffering interno del decodificador.
        val name = codec.name.lowercase()
        when {
            name.contains("qcom") || name.contains("qti") ->
                format.setInteger("vendor.qti-ext-dec-low-latency.enable", 1)
            name.contains("mtk") ->
                format.setInteger("vdec-lowlatency", 1)
        }
    }

    private fun connectionLoop(surface: Surface) {
        while (running) {
            var socket: Socket? = null
            var codec: MediaCodec? = null
            var drainThread: Thread? = null
            try {
                val s = Socket().apply {
                    tcpNoDelay = true
                    connect(InetSocketAddress(HOST, PORT), 2000)
                }
                socket = s
                Log.i(TAG, "Connected to $HOST:$PORT")

                val info = queryDisplayInfo()
                Protocol.writeHello(s.getOutputStream(), info[0], info[1], info[2], info[3])

                val decoder = MediaCodec.createDecoderByType(MIME_AVC)
                val format = MediaFormat.createVideoFormat(MIME_AVC, info[0], info[1])
                configureLowLatency(decoder, format)
                decoder.configure(format, surface, null, 0)
                decoder.start()
                codec = decoder
                Log.i(TAG, "Decoder started: ${decoder.name} (${info[0]}x${info[1]})")

                val sessionAlive = AtomicBoolean(true)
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

                val input = DataInputStream(BufferedInputStream(s.getInputStream(), 256 * 1024))
                while (running) {
                    val frame = Protocol.readFrame(input)
                    if (frame.type != FrameType.VIDEO || frame.payload.isEmpty()) continue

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
                sessionAlive.set(false)
            } catch (e: Exception) {
                if (running) {
                    Log.w(TAG, "Stream session ended: ${e.message}")
                }
            } finally {
                drainThread?.interrupt()
                runCatching { codec?.stop() }
                runCatching { codec?.release() }
                runCatching { socket?.close() }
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
