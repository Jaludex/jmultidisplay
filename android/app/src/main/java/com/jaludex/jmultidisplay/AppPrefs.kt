package com.jaludex.jmultidisplay

import android.content.Context
import android.media.MediaCodecList
import java.util.Locale

data class AppSettings(
    val host: String = AppPrefs.DEFAULT_HOST,
    val port: Int = AppPrefs.DEFAULT_PORT,
    val allowHevc: Boolean = true,
    val keepScreenOn: Boolean = true,
)

data class DecoderCaps(
    val codecName: String,
    val maxWidth: Int,
    val maxHeight: Int,
)

object AppPrefs {
    private const val PREFS_NAME = "jmultidisplay_prefs"
    private const val KEY_HOST = "host"
    private const val KEY_PORT = "port"
    private const val KEY_ALLOW_HEVC = "allow_hevc"
    private const val KEY_KEEP_SCREEN_ON = "keep_screen_on"

    const val DEFAULT_HOST = "127.0.0.1"
    const val DEFAULT_PORT = 27183
    const val MIME_AVC = "video/avc"
    const val MIME_HEVC = "video/hevc"

    fun load(context: Context): AppSettings {
        val sp = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val host = sp.getString(KEY_HOST, DEFAULT_HOST)?.trim().orEmpty().ifEmpty { DEFAULT_HOST }
        val port = sp.getInt(KEY_PORT, DEFAULT_PORT).coerceIn(1, 65535)
        return AppSettings(
            host = host,
            port = port,
            allowHevc = sp.getBoolean(KEY_ALLOW_HEVC, true),
            keepScreenOn = sp.getBoolean(KEY_KEEP_SCREEN_ON, true),
        )
    }

    fun save(context: Context, settings: AppSettings) {
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).edit()
            .putString(KEY_HOST, settings.host.trim().ifEmpty { DEFAULT_HOST })
            .putInt(KEY_PORT, settings.port.coerceIn(1, 65535))
            .putBoolean(KEY_ALLOW_HEVC, settings.allowHevc)
            .putBoolean(KEY_KEEP_SCREEN_ON, settings.keepScreenOn)
            .apply()
    }

    fun queryHwDecoderCaps(mime: String, reqLong: Int): DecoderCaps? {
        return runCatching {
            val list = MediaCodecList(MediaCodecList.REGULAR_CODECS)
            var fallback: DecoderCaps? = null
            for (info in list.codecInfos) {
                if (info.isEncoder) continue
                if (!info.supportedTypes.any { it.equals(mime, ignoreCase = true) }) continue
                val caps = runCatching { info.getCapabilitiesForType(mime).videoCapabilities }.getOrNull()
                    ?: continue
                val rawW = caps.supportedWidths.upper
                if (rawW <= 0) continue
                val alignW = caps.widthAlignment.coerceAtLeast(1)
                val targetW = reqLong.coerceIn(caps.supportedWidths.lower, rawW.coerceAtMost(2560))
                val probeW = ((targetW / alignW) * alignW).coerceIn(caps.supportedWidths.lower, rawW)
                val maxH = runCatching { caps.getSupportedHeightsFor(probeW).upper }.getOrDefault(0)
                if (maxH <= 0) continue
                val found = DecoderCaps(info.name, probeW, maxH)
                val name = info.name.lowercase(Locale.US)
                val isSoftware = name.startsWith("omx.google.") || name.startsWith("c2.android.")
                if (!isSoftware) return@runCatching found
                if (fallback == null) fallback = found
            }
            fallback
        }.getOrNull()
    }
}
