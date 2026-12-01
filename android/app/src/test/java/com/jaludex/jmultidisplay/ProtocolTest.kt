package com.jaludex.jmultidisplay

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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

    // Vector compartido de CONFIG con host/protocol (Rust): 1728x1080, rot=90, pts=0
    private val sharedConfigVector = byteArrayOf(
        0x02, 0x00, 0x00, 0x00, 0x0c,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x06, 0xc0.toByte(),
        0x00, 0x00, 0x04, 0x38,
        0x00, 0x00, 0x00, 0x5a,
    )

    // Vector compartido de INPUT con host/protocol (Rust): Down, id=0, x=32768, y=16384, pts=0
    private val sharedInputVector = byteArrayOf(
        0x04, 0x00, 0x00, 0x00, 0x0a,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00,
        0x00, 0x00, 0x80.toByte(), 0x00,
        0x00, 0x00, 0x40, 0x00,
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

    @Test
    fun extendedHelloIncludesCodecCaps() {
        val out = ByteArrayOutputStream()
        Protocol.writeHello(
            out = out,
            width = 2400,
            height = 1080,
            dpi = 395,
            refreshMhz = 120000,
            maxCodecW = 4096,
            maxCodecH = 2160,
        )
        val frame = Protocol.readFrame(ByteArrayInputStream(out.toByteArray()))
        assertEquals(FrameType.HELLO, frame.type)
        assertEquals(Protocol.HELLO_EXT_SIZE, frame.payload.size)
    }

    @Test
    fun configDecodeMatchesSharedVector() {
        val frame = Protocol.readFrame(ByteArrayInputStream(sharedConfigVector))
        assertEquals(FrameType.CONFIG, frame.type)
        assertEquals(0L, frame.ptsUs)
        val config = Protocol.decodeConfigPayload(frame.payload)
        assertEquals(ConfigPayload(width = 1728, height = 1080, rotationDeg = 90), config)
    }

    @Test
    fun v2HelloAndHevcConfigRoundtrip() {
        val out = ByteArrayOutputStream()
        Protocol.writeHello(
            out = out,
            width = 2400,
            height = 1080,
            dpi = 395,
            refreshMhz = 120000,
            maxCodecW = 4096,
            maxCodecH = 2160,
            codecFlags = Protocol.CODEC_FLAG_H264 or Protocol.CODEC_FLAG_HEVC,
        )
        val frame = Protocol.readFrame(ByteArrayInputStream(out.toByteArray()))
        assertEquals(FrameType.HELLO, frame.type)
        assertEquals(Protocol.HELLO_V2_SIZE, frame.payload.size)

        val cfgV2 = byteArrayOf(
            0x00, 0x00, 0x09, 0x60, // 2400
            0x00, 0x00, 0x04, 0x38, // 1080
            0x00, 0x00, 0x00, 0x00, // rot=0
            0x00, 0x00, 0x00, 0x01, // VideoCodec.HEVC
        )
        assertEquals(
            ConfigPayload(width = 2400, height = 1080, rotationDeg = 0, codec = VideoCodec.HEVC),
            Protocol.decodeConfigPayload(cfgV2),
        )
    }

    @Test
    fun inputEncodeMatchesSharedVector() {
        val bytes = Protocol.encodeInputFrame(
            action = InputAction.DOWN,
            pointerId = 0,
            xNorm = 32768,
            yNorm = 16384,
            ptsUs = 0L,
        )
        assertArrayEquals(sharedInputVector, bytes)
    }

    @Test
    fun fecRecoversSingleLossAndPairingUriParsesCleanly() {
        val payload = ByteArray(503) { ((it * 31) % 251).toByte() }
        val shards = FecCodec.encodeBlock(42, payload, 4)
        assertEquals(5, shards.size)

        for (dropIdx in shards.indices) {
            val dec = FecDecoder(8)
            var out: ByteArray? = null
            for (idx in shards.indices.reversed()) {
                if (idx == dropIdx) continue
                val wire = shards[idx].encode()
                val res = dec.pushShard(FecShard.decode(wire)!!)
                if (res != null) out = res
            }
            assertArrayEquals(payload, out)
        }

        val fp = "a".repeat(64)
        val parsed = AppPrefs.parsePairingUri("jmd://192.168.0.239:27183?pin=482910&fp=$fp")!!
        assertEquals("192.168.0.239", parsed.host)
        assertEquals(27183, parsed.port)
        assertEquals("482910", parsed.pin)
        assertEquals(fp, parsed.fingerprint)
        assertNull(AppPrefs.parsePairingUri("jmd://192.168.0.239:27183?pin=123456&fp=bad"))

        val authOut = ByteArrayOutputStream()
        Protocol.writeAuth(authOut, "482910")
        val authFrame = Protocol.readFrame(ByteArrayInputStream(authOut.toByteArray()))
        assertEquals(FrameType.AUTH, authFrame.type)
        assertEquals("482910", authFrame.payload.toString(Charsets.UTF_8))

        val fbOut = ByteArrayOutputStream()
        Protocol.writeFeedback(fbOut, 12_500L, 10, 598)
        val fbFrame = Protocol.readFrame(ByteArrayInputStream(fbOut.toByteArray()))
        assertEquals(FrameType.FEEDBACK, fbFrame.type)
        assertEquals(Protocol.FEEDBACK_SIZE, fbFrame.payload.size)

        val udpOut = ByteArrayOutputStream()
        Protocol.writeUdpSetup(udpOut, 41234)
        val udpFrame = Protocol.readFrame(ByteArrayInputStream(udpOut.toByteArray()))
        assertEquals(FrameType.UDP_SETUP, udpFrame.type)
        assertEquals(2, udpFrame.payload.size)

        val idrFrame = Protocol.readFrame(ByteArrayInputStream(Protocol.encodeRequestIdrFrame()))
        assertEquals(FrameType.REQUEST_IDR, idrFrame.type)
        assertEquals(0, idrFrame.payload.size)

        // Ráfaga de 4 pérdidas consecutivas con FEC intercalado (k=12, p=4).
        val burstPayload = ByteArray(13_500) { ((it * 29 + 7) % 253).toByte() }
        val burstShards = FecCodec.encodeBlockInterleaved(99, burstPayload, 12, 4)
        assertEquals(16, burstShards.size)
        val burstDec = FecDecoder(4)
        var burstOut: ByteArray? = null
        for (idx in burstShards.indices) {
            if (idx in 3..6) continue
            val wire = burstShards[idx].encode()
            val res = burstDec.pushShard(FecShard.decode(wire)!!)
            if (res != null) burstOut = res
        }
        assertArrayEquals(burstPayload, burstOut)
        assertEquals(1, burstDec.recoveredBlocks)

        // Detección Annex-B de keyframes H.264 (NAL 5 / 7) y HEVC (NAL 19 / 20 / 32).
        val h264Idr = byteArrayOf(0x00, 0x00, 0x00, 0x01, 0x65, 0x88.toByte())
        val h264P = byteArrayOf(0x00, 0x00, 0x01, 0x41, 0x9a.toByte())
        val hevcIdr = byteArrayOf(0x00, 0x00, 0x00, 0x01, (19 shl 1).toByte(), 0x01)
        val hevcTrail = byteArrayOf(0x00, 0x00, 0x01, (1 shl 1).toByte(), 0x01)
        assertEquals(true, MainActivity.isKeyFrameAu(false, h264Idr))
        assertEquals(false, MainActivity.isKeyFrameAu(false, h264P))
        assertEquals(true, MainActivity.isKeyFrameAu(true, hevcIdr))
        assertEquals(false, MainActivity.isKeyFrameAu(true, hevcTrail))
    }
}
