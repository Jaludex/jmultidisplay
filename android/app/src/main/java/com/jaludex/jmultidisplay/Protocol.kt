package com.jaludex.jmultidisplay

import java.io.DataInputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

object FrameType {
    const val HELLO: Byte = 1
    const val CONFIG: Byte = 2
    const val VIDEO: Byte = 3
    const val INPUT: Byte = 4
    const val PING: Byte = 5
    const val PONG: Byte = 6
    const val AUTH: Byte = 7
    const val AUTH_RESULT: Byte = 8
    const val FEEDBACK: Byte = 9
    const val UDP_SETUP: Byte = 10
    const val REQUEST_IDR: Byte = 11
}

data class Frame(
    val type: Byte,
    val ptsUs: Long,
    val payload: ByteArray,
)

object VideoCodec {
    const val H264 = 0
    const val HEVC = 1
}

data class ConfigPayload(
    val width: Int,
    val height: Int,
    val rotationDeg: Int,
    val codec: Int = VideoCodec.H264,
)

object InputAction {
    const val DOWN: Byte = 0
    const val MOVE: Byte = 1
    const val UP: Byte = 2
}

object Protocol {
    const val HEADER_SIZE = 13
    const val HELLO_SIZE = 16
    const val HELLO_EXT_SIZE = 24
    const val HELLO_V2_SIZE = 28
    const val CONFIG_SIZE = 12
    const val CONFIG_V2_SIZE = 16
    const val INPUT_SIZE = 10
    const val FEEDBACK_SIZE = 8
    const val CODEC_FLAG_H264 = 1
    const val CODEC_FLAG_HEVC = 2
    private const val MAX_PAYLOAD_BYTES = 16 * 1024 * 1024

    fun encodeFrame(type: Byte, ptsUs: Long, payload: ByteArray): ByteArray {
        val buf = ByteBuffer.allocate(HEADER_SIZE + payload.size).order(ByteOrder.BIG_ENDIAN)
        buf.put(type)
        buf.putInt(payload.size)
        buf.putLong(ptsUs)
        buf.put(payload)
        return buf.array()
    }

    fun encodeHelloPayload(
        width: Int,
        height: Int,
        dpi: Int,
        refreshMhz: Int,
        maxCodecW: Int = 0,
        maxCodecH: Int = 0,
        codecFlags: Int = 0,
    ): ByteArray {
        val v2 = codecFlags != 0
        val ext = !v2 && maxCodecW > 0 && maxCodecH > 0
        val size = when {
            v2 -> HELLO_V2_SIZE
            ext -> HELLO_EXT_SIZE
            else -> HELLO_SIZE
        }
        val bb = ByteBuffer.allocate(size).order(ByteOrder.BIG_ENDIAN)
            .putInt(width)
            .putInt(height)
            .putInt(dpi)
            .putInt(refreshMhz)
        if (v2 || ext) {
            bb.putInt(maxCodecW).putInt(maxCodecH)
        }
        if (v2) {
            bb.putInt(codecFlags)
        }
        return bb.array()
    }

    fun writeHello(
        out: OutputStream,
        width: Int,
        height: Int,
        dpi: Int,
        refreshMhz: Int,
        ptsUs: Long = 0L,
        maxCodecW: Int = 0,
        maxCodecH: Int = 0,
        codecFlags: Int = 0,
    ) {
        val payload = encodeHelloPayload(width, height, dpi, refreshMhz, maxCodecW, maxCodecH, codecFlags)
        val frame = encodeFrame(FrameType.HELLO, ptsUs, payload)
        out.write(frame)
        out.flush()
    }

    fun writePing(out: OutputStream, ptsUs: Long) {
        out.write(encodeFrame(FrameType.PING, ptsUs, ByteArray(0)))
        out.flush()
    }

    fun writeAuth(out: OutputStream, pin: String) {
        val bytes = pin.trim().toByteArray(Charsets.UTF_8)
        out.write(encodeFrame(FrameType.AUTH, 0L, bytes))
        out.flush()
    }

    fun writeUdpSetup(out: OutputStream, udpPort: Int) {
        val payload = ByteBuffer.allocate(2).order(ByteOrder.BIG_ENDIAN)
            .putShort(udpPort.toShort())
            .array()
        out.write(encodeFrame(FrameType.UDP_SETUP, 0L, payload))
        out.flush()
    }

    fun encodeRequestIdrFrame(): ByteArray = encodeFrame(FrameType.REQUEST_IDR, 0L, ByteArray(0))

    fun writeFeedback(out: OutputStream, rttUs: Long, lossPermille: Int, rxFpsX10: Int) {
        val payload = ByteBuffer.allocate(FEEDBACK_SIZE).order(ByteOrder.BIG_ENDIAN)
            .putInt(rttUs.coerceIn(0L, 0xFFFF_FFFFL).toInt())
            .putShort(lossPermille.coerceIn(0, 1000).toShort())
            .putShort(rxFpsX10.coerceIn(0, 65535).toShort())
            .array()
        out.write(encodeFrame(FrameType.FEEDBACK, 0L, payload))
        out.flush()
    }

    fun encodeInputFrame(
        action: Byte,
        pointerId: Byte,
        xNorm: Int,
        yNorm: Int,
        ptsUs: Long = 0L,
    ): ByteArray {
        val payload = ByteBuffer.allocate(INPUT_SIZE).order(ByteOrder.BIG_ENDIAN)
            .put(action)
            .put(pointerId)
            .putInt(xNorm)
            .putInt(yNorm)
            .array()
        return encodeFrame(FrameType.INPUT, ptsUs, payload)
    }

    fun decodeConfigPayload(payload: ByteArray): ConfigPayload {
        if (payload.size != CONFIG_SIZE && payload.size != CONFIG_V2_SIZE) {
            throw IOException("Invalid CONFIG payload length: ${payload.size}")
        }
        val bb = ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN)
        val width = bb.int
        val height = bb.int
        val rotationDeg = bb.int
        val codec = if (payload.size == CONFIG_V2_SIZE) bb.int else VideoCodec.H264
        if (codec != VideoCodec.H264 && codec != VideoCodec.HEVC) {
            throw IOException("Unknown video codec: $codec")
        }
        return ConfigPayload(
            width = width,
            height = height,
            rotationDeg = rotationDeg,
            codec = codec,
        )
    }

    fun readFrame(input: InputStream): Frame {
        val dis = if (input is DataInputStream) input else DataInputStream(input)
        val header = ByteArray(HEADER_SIZE)
        dis.readFully(header)
        val bb = ByteBuffer.wrap(header).order(ByteOrder.BIG_ENDIAN)
        val type = bb.get()
        val length = bb.int
        val ptsUs = bb.long
        if (length < 0 || length > MAX_PAYLOAD_BYTES) {
            throw IOException("Invalid frame payload length: $length")
        }
        val payload = ByteArray(length)
        dis.readFully(payload)
        return Frame(type, ptsUs, payload)
    }
}
