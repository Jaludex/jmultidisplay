package com.jaludex.jmultidisplay

import java.nio.ByteBuffer
import java.nio.ByteOrder

data class FecShard(
    val blockId: Int,
    val shardIdx: Int,
    val dataShards: Int,
    val parityShards: Int,
    val data: ByteArray,
) {
    fun encode(): ByteArray {
        val bb = ByteBuffer.allocate(10 + data.size).order(ByteOrder.BIG_ENDIAN)
            .putInt(blockId)
            .putShort(shardIdx.toShort())
            .putShort(dataShards.toShort())
            .putShort(parityShards.toShort())
            .put(data)
        return bb.array()
    }

    companion object {
        fun decode(buf: ByteArray): FecShard? {
            if (buf.size < 10) return null
            val bb = ByteBuffer.wrap(buf).order(ByteOrder.BIG_ENDIAN)
            val blockId = bb.int
            val shardIdx = bb.short.toInt() and 0xFFFF
            val dataShards = bb.short.toInt() and 0xFFFF
            val parityShards = bb.short.toInt() and 0xFFFF
            val total = dataShards + parityShards
            if (dataShards <= 0 || dataShards > 512 || parityShards <= 0 || parityShards > 32 || shardIdx >= total) {
                return null
            }
            val data = ByteArray(buf.size - 10)
            bb.get(data)
            return FecShard(blockId, shardIdx, dataShards, parityShards, data)
        }
    }
}

object FecCodec {
    fun encodeBlockInterleaved(
        blockId: Int,
        payload: ByteArray,
        dataShards: Int,
        parityShards: Int,
    ): List<FecShard> {
        val k = dataShards.coerceAtLeast(1)
        val p = parityShards.coerceIn(1, k)
        val totalLen = 4 + payload.size
        val shardLen = ((totalLen + k - 1) / k).coerceAtLeast(1)
        val framed = ByteArray(k * shardLen)
        ByteBuffer.wrap(framed).order(ByteOrder.BIG_ENDIAN).putInt(payload.size)
        System.arraycopy(payload, 0, framed, 4, payload.size)

        val parities = Array(p) { ByteArray(shardLen) }
        val out = ArrayList<FecShard>(k + p)
        for (i in 0 until k) {
            val chunk = framed.copyOfRange(i * shardLen, (i + 1) * shardLen)
            val par = parities[i % p]
            for (j in 0 until shardLen) {
                par[j] = (par[j].toInt() xor chunk[j].toInt()).toByte()
            }
            out.add(FecShard(blockId, i, k, p, chunk))
        }
        for (s in 0 until p) {
            out.add(FecShard(blockId, k + s, k, p, parities[s]))
        }
        return out
    }

    fun encodeBlock(blockId: Int, payload: ByteArray, dataShards: Int): List<FecShard> =
        encodeBlockInterleaved(blockId, payload, dataShards, 1)
}

class FecDecoder(private val maxBlocks: Int = 16) {
    private class PendingBlock(val dataShards: Int, val parityShards: Int, val shardLen: Int) {
        val shards = arrayOfNulls<ByteArray>(dataShards + parityShards)
        var received = 0
    }

    var recoveredBlocks: Int = 0
        private set

    private val blocks = LinkedHashMap<Int, PendingBlock>()

    fun pushShard(shard: FecShard): ByteArray? {
        val k = shard.dataShards
        val p = shard.parityShards
        val total = k + p
        if (k <= 0 || p <= 0 || shard.shardIdx < 0 || shard.shardIdx >= total || shard.data.isEmpty()) return null
        val block = blocks.getOrPut(shard.blockId) {
            if (blocks.size >= maxBlocks) {
                val oldestKey = blocks.keys.firstOrNull()
                if (oldestKey != null) blocks.remove(oldestKey)
            }
            PendingBlock(k, p, shard.data.size)
        }
        if (block.dataShards != k || block.parityShards != p || block.shardLen != shard.data.size) return null
        if (block.shards[shard.shardIdx] == null) {
            block.shards[shard.shardIdx] = shard.data
            block.received++
        }
        if (block.received < k) return null

        // Verifica primero que todos los stripes intercalados s in 0..p sean recuperables.
        for (s in 0 until p) {
            var missing = 0
            var i = s
            while (i < k) {
                if (block.shards[i] == null) missing++
                i += p
            }
            if (missing > 1 || (missing == 1 && block.shards[k + s] == null)) return null
        }

        val recoveredSlots = arrayOfNulls<ByteArray>(k)
        var usedParity = false
        for (s in 0 until p) {
            var miss = -1
            var i = s
            while (i < k) {
                if (block.shards[i] == null) miss = i
                i += p
            }
            if (miss >= 0) {
                usedParity = true
                val rec = block.shards[k + s]!!.copyOf()
                var j = s
                while (j < k) {
                    if (j != miss) {
                        val src = block.shards[j]!!
                        for (b in rec.indices) {
                            rec[b] = (rec[b].toInt() xor src[b].toInt()).toByte()
                        }
                    }
                    j += p
                }
                recoveredSlots[miss] = rec
            }
        }

        val assembled = ByteArray(k * block.shardLen)
        for (i in 0 until k) {
            val src = block.shards[i] ?: recoveredSlots[i]!!
            System.arraycopy(src, 0, assembled, i * block.shardLen, block.shardLen)
        }

        blocks.remove(shard.blockId)
        if (usedParity) recoveredBlocks++
        if (assembled.size < 4) return null
        val origLen = ByteBuffer.wrap(assembled, 0, 4).order(ByteOrder.BIG_ENDIAN).int
        if (origLen < 0 || 4 + origLen > assembled.size) return null
        return assembled.copyOfRange(4, 4 + origLen)
    }
}
