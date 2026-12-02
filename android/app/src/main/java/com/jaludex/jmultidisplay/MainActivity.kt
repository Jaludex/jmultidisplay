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
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import java.io.BufferedInputStream
import java.io.DataInputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import java.util.Locale
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.TrustManager
import javax.net.ssl.X509TrustManager
import kotlin.math.roundToInt

class MainActivity : Activity(), SurfaceHolder.Callback {

    companion object {
        private const val TAG = "jmultidisplay"
        private const val PING_INTERVAL_NS = 2_000_000_000L
        private const val IDR_REQUEST_COOLDOWN_NS = 250_000_000L

        internal fun isKeyFrameAu(isHevc: Boolean, au: ByteArray): Boolean {
            var i = 0
            while (i + 3 < au.size) {
                val startLen = when {
                    i + 4 < au.size && au[i] == 0.toByte() && au[i + 1] == 0.toByte() &&
                        au[i + 2] == 0.toByte() && au[i + 3] == 1.toByte() -> 4
                    au[i] == 0.toByte() && au[i + 1] == 0.toByte() && au[i + 2] == 1.toByte() -> 3
                    else -> {
                        i++
                        continue
                    }
                }
                val nalHdr = au[i + startLen].toInt() and 0xFF
                if (isHevc) {
                    val nalType = (nalHdr ushr 1) and 0x3F
                    if (nalType == 19 || nalType == 20 || nalType == 32) return true
                } else {
                    val nalType = nalHdr and 0x1F
                    if (nalType == 5 || nalType == 7) return true
                }
                i += startLen + 1
            }
            return false
        }
    }

    private class VideoAu(val ptsUs: Long, val payload: ByteArray)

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
        val logoView = ImageView(this).apply {
            setImageResource(R.drawable.ic_logo)
            scaleType = ImageView.ScaleType.FIT_CENTER
            contentDescription = getString(R.string.app_name)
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
            text = formatTargetLabel(settings)
            setTextColor(0xFF94A3B8.toInt())
            textSize = 12f
        }
        val openScreen: (String) -> Unit = { screen ->
            startActivity(
                Intent(this@MainActivity, SettingsActivity::class.java)
                    .putExtra(SettingsActivity.EXTRA_SCREEN, screen),
            )
        }
        val makeActionBtn: (Int, Int, String) -> Button = { labelRes, bgColor, screen ->
            Button(this).apply {
                text = getString(labelRes)
                setTextColor(Color.WHITE)
                textSize = 12f
                isAllCaps = false
                background = GradientDrawable().apply {
                    setColor(bgColor)
                    cornerRadius = dp(10).toFloat()
                }
                setPadding(dp(14), dp(9), dp(14), dp(9))
                setOnClickListener { openScreen(screen) }
            }
        }
        val usbBtn = makeActionBtn(R.string.btn_usb_connect, 0xFF0F766E.toInt(), SettingsActivity.SCREEN_USB)
        val wifiBtn = makeActionBtn(R.string.btn_wifi_connect, 0xFF2563EB.toInt(), SettingsActivity.SCREEN_WIRELESS)
        val settingsBtn = makeActionBtn(R.string.btn_settings, 0xFF334155.toInt(), SettingsActivity.SCREEN_GENERAL)
        val actionsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            addView(usbBtn)
            addView(
                wifiBtn,
                LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                ).apply { leftMargin = dp(8) },
            )
            addView(
                settingsBtn,
                LinearLayout.LayoutParams(
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                    LinearLayout.LayoutParams.WRAP_CONTENT,
                ).apply { leftMargin = dp(8) },
            )
        }
        overlayBox = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            background = GradientDrawable().apply {
                setColor(0xD9111827.toInt())
                cornerRadius = dp(16).toFloat()
                setStroke(dp(1), 0xFF334155.toInt())
            }
            setPadding(dp(24), dp(20), dp(24), dp(20))
            addView(
                logoView,
                LinearLayout.LayoutParams(dp(56), dp(56)).apply { bottomMargin = dp(8) },
            )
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
                actionsRow,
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

    private fun formatTargetLabel(s: AppSettings): String =
        if (s.useTls) "TLS ${s.host}:${s.port}" else "${s.host}:${s.port}"

    override fun onResume() {
        super.onResume()
        val updated = AppPrefs.load(this)
        val connChanged = updated.host != settings.host ||
            updated.port != settings.port ||
            updated.allowHevc != settings.allowHevc ||
            updated.useTls != settings.useTls ||
            updated.pin != settings.pin ||
            updated.certFingerprint != settings.certFingerprint
        settings = updated
        targetOverlay.text = formatTargetLabel(updated)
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

    private fun enqueueControlFrame(frame: ByteArray) {
        if (!txQueue.offer(frame)) {
            txQueue.poll()
            txQueue.offer(frame)
        }
    }

    private fun enqueueTouchFrame(action: Byte, pointerId: Int, x: Float, y: Float, w: Float, h: Float) {
        if (pointerId !in 0..9) return
        val xNorm = ((x / w) * 65535f).roundToInt().coerceIn(0, 65535)
        val yNorm = ((y / h) * 65535f).roundToInt().coerceIn(0, 65535)
        enqueueControlFrame(Protocol.encodeInputFrame(action, pointerId.toByte(), xNorm, yNorm))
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

    private fun connectSocket(cfgPrefs: AppSettings): Socket {
        val plain = Socket().apply {
            tcpNoDelay = true
            connect(InetSocketAddress(cfgPrefs.host, cfgPrefs.port), 3000)
        }
        if (!cfgPrefs.useTls) {
            return plain
        }
        val expectedFp = AppPrefs.normalizeFingerprint(cfgPrefs.certFingerprint)
        if (!AppPrefs.isValidFingerprint(expectedFp)) {
            plain.close()
            throw IllegalStateException("Invalid pinned TLS fingerprint")
        }
        val trustMgr = object : X509TrustManager {
            override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) = Unit
            override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
                val leaf = chain?.firstOrNull()
                    ?: throw CertificateException("Empty TLS certificate chain")
                val digest = MessageDigest.getInstance("SHA-256").digest(leaf.encoded)
                val actualFp = digest.joinToString("") { "%02x".format(it) }
                if (!MessageDigest.isEqual(actualFp.toByteArray(), expectedFp.toByteArray())) {
                    throw CertificateException("TLS fingerprint mismatch: $actualFp != $expectedFp")
                }
            }
            override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
        }
        val sslCtx = SSLContext.getInstance("TLS")
        sslCtx.init(null, arrayOf<TrustManager>(trustMgr), SecureRandom())
        val sslSock = sslCtx.socketFactory.createSocket(plain, cfgPrefs.host, cfgPrefs.port, true) as SSLSocket
        sslSock.tcpNoDelay = true
        sslSock.startHandshake()
        return sslSock
    }

    private fun connectionLoop(surface: Surface, reqWidth: Int, reqHeight: Int) {
        while (running) {
            val cfgPrefs = settings
            var socket: Socket? = null
            var udpSock: DatagramSocket? = null
            var codec: MediaCodec? = null
            var drainThread: Thread? = null
            var txThread: Thread? = null
            var decodeThread: Thread? = null
            var udpThread: Thread? = null
            val sessionAlive = AtomicBoolean(true)
            val txLock = Any()
            val videoFrames = AtomicInteger(0)
            val totalBlocks = AtomicInteger(0)
            val lostBlocks = AtomicInteger(0)
            val udpFecRecovered = AtomicInteger(0)
            val idrRequests = AtomicInteger(0)
            var authFailed = false
            try {
                val s = connectSocket(cfgPrefs)
                socket = s
                activeSocket = s
                txQueue.clear()
                Log.i(
                    TAG,
                    "Connected to ${cfgPrefs.host}:${cfgPrefs.port} (tls=${cfgPrefs.useTls}, surface=${reqWidth}x${reqHeight})",
                )

                val out = s.getOutputStream()
                val input = DataInputStream(BufferedInputStream(s.getInputStream(), 32 * 1024))
                setOverlayStatus(R.string.status_connecting)

                var udpKey: ByteArray? = null
                if (cfgPrefs.useTls) {
                    synchronized(txLock) {
                        Protocol.writeAuth(out, cfgPrefs.pin)
                    }
                    val authReply = Protocol.readFrame(input)
                    if (authReply.type != FrameType.AUTH_RESULT ||
                        authReply.payload.isEmpty() ||
                        authReply.payload[0].toInt() != 1
                    ) {
                        authFailed = true
                        setOverlayStatus(R.string.status_auth_failed)
                        throw IllegalStateException("PIN authentication rejected by host")
                    }
                    Log.i(TAG, "TLS + PIN authentication accepted")

                    val ds = DatagramSocket(0).apply {
                        receiveBufferSize = 512 * 1024
                        soTimeout = 500
                        runCatching { trafficClass = 0x88 } // DSCP AF41 / WMM AC_VI (Video)
                    }
                    udpSock = ds
                    synchronized(txLock) {
                        Protocol.writeUdpSetup(out, ds.localPort)
                    }
                    val udpReply = Protocol.readFrame(input)
                    if (udpReply.type != FrameType.UDP_SETUP || udpReply.payload.size != 16) {
                        throw IllegalStateException("Invalid UDP_SETUP response (${udpReply.payload.size}B)")
                    }
                    udpKey = udpReply.payload
                    Log.i(TAG, "UDP video channel ready on port ${ds.localPort} (AES-128-GCM + XOR-FEC)")
                }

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

                synchronized(txLock) {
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
                }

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

                val isHevc = cfg.codec == VideoCodec.HEVC
                val mime = if (isHevc) AppPrefs.MIME_HEVC else AppPrefs.MIME_AVC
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

                val framePeriodNs = if (refreshMhz > 0) {
                    (1_000_000_000_000L / refreshMhz).coerceIn(8_000_000L, 33_333_333L)
                } else {
                    16_666_667L
                }
                drainThread = Thread({
                    val bufInfo = MediaCodec.BufferInfo()
                    var lastRenderNs = 0L
                    while (running && sessionAlive.get()) {
                        try {
                            val outIdx = decoder.dequeueOutputBuffer(bufInfo, 10_000)
                            if (outIdx >= 0) {
                                val nowNs = System.nanoTime()
                                val renderNs = if (cfgPrefs.useTls) {
                                    // Suaviza picos de jitter WiFi (~25 ms de colchón respecto al VSync).
                                    val cushionNs = (framePeriodNs * 3L) / 2L
                                    maxOf(nowNs + cushionNs, lastRenderNs + framePeriodNs)
                                        .coerceAtMost(nowNs + 3L * framePeriodNs)
                                        .also { lastRenderNs = it }
                                } else {
                                    nowNs
                                }
                                decoder.releaseOutputBuffer(outIdx, renderNs)
                            }
                        } catch (_: IllegalStateException) {
                            break
                        }
                    }
                }, "jmd-drain").apply { start() }

                val videoQueue = ArrayBlockingQueue<VideoAu>(8)
                decodeThread = Thread({
                    while (running && sessionAlive.get()) {
                        val au = try {
                            videoQueue.poll(100, TimeUnit.MILLISECONDS)
                        } catch (_: InterruptedException) {
                            break
                        } ?: continue
                        try {
                            var inIdx = -1
                            while (running && sessionAlive.get() && inIdx < 0) {
                                inIdx = decoder.dequeueInputBuffer(10_000)
                            }
                            if (inIdx < 0) break
                            val inBuf = decoder.getInputBuffer(inIdx) ?: continue
                            inBuf.clear()
                            if (au.payload.size > inBuf.capacity()) {
                                Log.w(TAG, "Dropping oversized AU: ${au.payload.size} > ${inBuf.capacity()}")
                                decoder.queueInputBuffer(inIdx, 0, 0, au.ptsUs, 0)
                                continue
                            }
                            inBuf.put(au.payload)
                            decoder.queueInputBuffer(inIdx, 0, au.payload.size, au.ptsUs, 0)
                        } catch (_: IllegalStateException) {
                            break
                        }
                    }
                }, "jmd-decode").apply { start() }

                val activeKey = udpKey
                val activeDs = udpSock
                if (activeKey != null && activeDs != null) {
                    udpThread = Thread({
                        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
                        val secretKey = SecretKeySpec(activeKey, "AES")
                        val fecDecoder = FecDecoder(maxBlocks = 16)
                        val rxBuf = ByteArray(2048)
                        val pkt = DatagramPacket(rxBuf, rxBuf.size)
                        var lastCompletedBlock = 0
                        var awaitingKeyFrame = false
                        var lastIdrReqNs = 0L

                        fun maybeRequestIdr() {
                            val nowNs = System.nanoTime()
                            if (nowNs - lastIdrReqNs >= IDR_REQUEST_COOLDOWN_NS) {
                                lastIdrReqNs = nowNs
                                idrRequests.incrementAndGet()
                                enqueueControlFrame(Protocol.encodeRequestIdrFrame())
                            }
                        }

                        while (running && sessionAlive.get()) {
                            try {
                                pkt.setData(rxBuf, 0, rxBuf.size)
                                activeDs.receive(pkt)
                            } catch (_: SocketTimeoutException) {
                                continue
                            } catch (_: Exception) {
                                break
                            }
                            val len = pkt.length
                            if (pkt.address != s.inetAddress || len <= 12 + 16) continue
                            val plain = try {
                                cipher.init(Cipher.DECRYPT_MODE, secretKey, GCMParameterSpec(128, rxBuf, 0, 12))
                                cipher.doFinal(rxBuf, 12, len - 12)
                            } catch (_: Exception) {
                                continue
                            }
                            val shard = FecShard.decode(plain) ?: continue
                            if (lastCompletedBlock > 0 && shard.blockId <= lastCompletedBlock) continue
                            if (lastCompletedBlock > 0 && shard.blockId - lastCompletedBlock >= 3 && !awaitingKeyFrame) {
                                awaitingKeyFrame = true
                                maybeRequestIdr()
                            }

                            val prevFecRec = fecDecoder.recoveredBlocks
                            val full = fecDecoder.pushShard(shard) ?: continue
                            if (fecDecoder.recoveredBlocks > prevFecRec) {
                                udpFecRecovered.incrementAndGet()
                            }
                            if (full.size <= 8) continue
                            if (lastCompletedBlock > 0 && shard.blockId > lastCompletedBlock + 1) {
                                lostBlocks.addAndGet(shard.blockId - lastCompletedBlock - 1)
                                awaitingKeyFrame = true
                            }
                            lastCompletedBlock = shard.blockId
                            totalBlocks.incrementAndGet()

                            val ptsUs = ByteBuffer.wrap(full, 0, 8).order(ByteOrder.BIG_ENDIAN).long
                            val au = full.copyOfRange(8, full.size)
                            if (awaitingKeyFrame) {
                                if (!isKeyFrameAu(isHevc, au)) {
                                    maybeRequestIdr()
                                    continue
                                }
                                awaitingKeyFrame = false
                            }
                            videoFrames.incrementAndGet()
                            if (!videoQueue.offer(VideoAu(ptsUs, au))) {
                                awaitingKeyFrame = true
                                maybeRequestIdr()
                            }
                        }
                    }, "jmd-udp-rx").apply { start() }
                }

                txThread = Thread({
                    var lastPingNs = 0L
                    while (running && sessionAlive.get()) {
                        try {
                            val nowNs = System.nanoTime()
                            if (nowNs - lastPingNs >= PING_INTERVAL_NS) {
                                synchronized(txLock) {
                                    Protocol.writePing(out, nowNs / 1000L)
                                }
                                lastPingNs = nowNs
                            }
                            val pkt = txQueue.poll(100, TimeUnit.MILLISECONDS)
                            if (pkt != null) {
                                synchronized(txLock) {
                                    out.write(pkt)
                                    out.flush()
                                }
                            }
                        } catch (_: Exception) {
                            break
                        }
                    }
                }, "jmd-tx").apply { start() }

                var lastStatsNs = System.nanoTime()
                while (running) {
                    val frame = Protocol.readFrame(input)
                    when (frame.type) {
                        FrameType.PONG -> {
                            val nowNs = System.nanoTime()
                            val rttUs = (nowNs / 1000L - frame.ptsUs).coerceAtLeast(0L)
                            val rttMs = rttUs / 1000.0
                            Log.i(TAG, String.format(Locale.US, "PING RTT: %.2f ms", rttMs))
                            if (cfgPrefs.useTls) {
                                val elapsedSec = ((nowNs - lastStatsNs) / 1e9).coerceAtLeast(0.1)
                                val count = videoFrames.getAndSet(0)
                                val okBlocks = totalBlocks.getAndSet(0)
                                val badBlocks = lostBlocks.getAndSet(0)
                                val fecRec = udpFecRecovered.getAndSet(0)
                                val idrReq = idrRequests.getAndSet(0)
                                lastStatsNs = nowNs
                                val rxFpsX10 = ((count / elapsedSec) * 10.0).roundToInt()
                                val totalWin = okBlocks + badBlocks
                                val lossPermille = if (totalWin > 0) {
                                    ((badBlocks * 1000.0) / totalWin).roundToInt().coerceIn(0, 1000)
                                } else {
                                    0
                                }
                                Log.i(
                                    TAG,
                                    String.format(
                                        Locale.US,
                                        "UDP RX: %.1f fps | fec_rec=%d | lost=%d | idr_req=%d",
                                        rxFpsX10 / 10.0,
                                        fecRec,
                                        badBlocks,
                                        idrReq,
                                    ),
                                )
                                synchronized(txLock) {
                                    Protocol.writeFeedback(out, rttUs, lossPermille, rxFpsX10)
                                }
                            }
                        }
                        FrameType.VIDEO -> {
                            if (frame.payload.isEmpty()) continue
                            videoFrames.incrementAndGet()
                            // Por TCP/USB aplicamos backpressure sin bloquear indefinidamente si decodeThread termina.
                            val au = VideoAu(frame.ptsUs, frame.payload)
                            while (running && sessionAlive.get()) {
                                if (videoQueue.offer(au, 200, TimeUnit.MILLISECONDS)) break
                            }
                        }
                    }
                }
            } catch (e: Exception) {
                if (running) {
                    Log.w(TAG, "Stream session ended: ${e.message}")
                }
            } finally {
                sessionAlive.set(false)
                if (!authFailed) {
                    setOverlayStatus(R.string.status_waiting)
                }
                txThread?.interrupt()
                udpThread?.interrupt()
                decodeThread?.interrupt()
                drainThread?.interrupt()
                runCatching { udpSock?.close() }
                runCatching { codec?.stop() }
                runCatching { codec?.release() }
                runCatching { socket?.close() }
                if (activeSocket === socket) activeSocket = null
                txThread?.join(200)
                udpThread?.join(200)
                decodeThread?.join(200)
                drainThread?.join(200)
            }

            if (running) {
                try {
                    Thread.sleep(if (authFailed) 2000L else 500L)
                } catch (_: InterruptedException) {
                    break
                }
            }
        }
    }
}
