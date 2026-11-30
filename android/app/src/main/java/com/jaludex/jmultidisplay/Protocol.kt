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
}

data class Frame(
    val type: Byte,
    val ptsUs: Long,
    val payload: ByteArray,
)

data class ConfigPayload(
    val width: Int,
    val height: Int,
    val rotationDeg: Int,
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
    const val CONFIG_SIZE = 12
    const val INPUT_SIZE = 10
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
    ): ByteArray {
        val ext = maxCodecW > 0 && maxCodecH > 0
        val size = if (ext) HELLO_EXT_SIZE else HELLO_SIZE
        val bb = ByteBuffer.allocate(size).order(ByteOrder.BIG_ENDIAN)
            .putInt(width)
            .putInt(height)
            .putInt(dpi)
            .putInt(refreshMhz)
        if (ext) {
            bb.putInt(maxCodecW).putInt(maxCodecH)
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
    ) {
        val payload = encodeHelloPayload(width, height, dpi, refreshMhz, maxCodecW, maxCodecH)
        val frame = encodeFrame(FrameType.HELLO, ptsUs, payload)
        out.write(frame)
        out.flush()
    }

    fun writePing(out: OutputStream, ptsUs: Long) {
        out.write(encodeFrame(FrameType.PING, ptsUs, ByteArray(0)))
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
        if (payload.size != CONFIG_SIZE) {
            throw IOException("Invalid CONFIG payload length: ${payload.size}")
        }
        val bb = ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN)
        return ConfigPayload(
            width = bb.int,
            height = bb.int,
            rotationDeg = bb.int,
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
