package com.jaludex.jmultidisplay

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

class ProtocolTest {

    // Vector compartido con tools/spike/virtual_screen.py y host/protocol (Rust)
    private val sharedHelloVector = byteArrayOf(
        0x01, 0x00, 0x00, 0x00, 0x10,
        0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08,
        0x00, 0x00, 0x07, 0x80.toByte(),
        0x00, 0x00, 0x04, 0xb0.toByte(),
        0x00, 0x00, 0x00, 0xe0.toByte(),
        0x00, 0x00, 0xea.toByte(), 0x60,
    )

    @Test
    fun helloRoundtripMatchesSharedVector() {
        val out = ByteArrayOutputStream()
        Protocol.writeHello(
            out = out,
            width = 1920,
            height = 1200,
            dpi = 224,
            refreshMhz = 60000,
            ptsUs = 0x0102030405060708L,
        )
        val bytes = out.toByteArray()
        assertArrayEquals(sharedHelloVector, bytes)

        val frame = Protocol.readFrame(ByteArrayInputStream(bytes))
        assertEquals(FrameType.HELLO, frame.type)
        assertEquals(0x0102030405060708L, frame.ptsUs)
        assertArrayEquals(sharedHelloVector.copyOfRange(Protocol.HEADER_SIZE, sharedHelloVector.size), frame.payload)
    }
}
