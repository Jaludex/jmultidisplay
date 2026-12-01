package com.jaludex.jmultidisplay

import java.nio.ByteBuffer
import java.nio.ByteOrder

data class FecShard(
    val blockId: Int,
    val shardIdx: Int,
    val dataShards: Int,
    val data: ByteArray,
) {
    fun encode(): ByteArray {
        val bb = ByteBuffer.allocate(8 + data.size).order(ByteOrder.BIG_ENDIAN)
            .putInt(blockId)
            .putShort(shardIdx.toShort())
            .putShort(dataShards.toShort())
            .put(data)
        return bb.array()
    }

    companion object {
        fun decode(buf: ByteArray): FecShard? {
            if (buf.size < 8) return null
            val bb = ByteBuffer.wrap(buf).order(ByteOrder.BIG_ENDIAN)
            val blockId = bb.int
            val shardIdx = bb.short.toInt() and 0xFFFF
            val dataShards = bb.short.toInt() and 0xFFFF
            if (dataShards <= 0 || shardIdx > dataShards) return null
            val data = ByteArray(buf.size - 8)
            bb.get(data)
            return FecShard(blockId, shardIdx, dataShards, data)
        }
    }
}

object FecCodec {
    fun encodeBlock(blockId: Int, payload: ByteArray, dataShards: Int): List<FecShard> {
        val k = dataShards.coerceAtLeast(1)
        val totalLen = 4 + payload.size
        val shardLen = ((totalLen + k - 1) / k).coerceAtLeast(1)
        val framed = ByteArray(k * shardLen)
        ByteBuffer.wrap(framed).order(ByteOrder.BIG_ENDIAN).putInt(payload.size)
        System.arraycopy(payload, 0, framed, 4, payload.size)

        val parity = ByteArray(shardLen)
        val out = ArrayList<FecShard>(k + 1)
        for (i in 0 until k) {
            val chunk = framed.copyOfRange(i * shardLen, (i + 1) * shardLen)
            for (j in 0 until shardLen) {
                parity[j] = (parity[j].toInt() xor chunk[j].toInt()).toByte()
            }
            out.add(FecShard(blockId, i, k, chunk))
        }
        out.add(FecShard(blockId, k, k, parity))
        return out
    }
}

class FecDecoder(private val maxBlocks: Int = 16) {
    private class PendingBlock(val dataShards: Int, val shardLen: Int) {
        val shards = arrayOfNulls<ByteArray>(dataShards + 1)
        var received = 0
    }

    private val blocks = LinkedHashMap<Int, PendingBlock>()

    fun pushShard(shard: FecShard): ByteArray? {
        val k = shard.dataShards
        if (k <= 0 || shard.shardIdx < 0 || shard.shardIdx > k || shard.data.isEmpty()) return null
        val block = blocks.getOrPut(shard.blockId) {
            if (blocks.size >= maxBlocks) {
                val oldestKey = blocks.keys.firstOrNull()
                if (oldestKey != null) blocks.remove(oldestKey)
            }
            PendingBlock(k, shard.data.size)
        }
        if (block.dataShards != k || block.shardLen != shard.data.size) return null
        if (block.shards[shard.shardIdx] == null) {
            block.shards[shard.shardIdx] = shard.data
            block.received++
        }
        if (block.received < k) return null

        val missing = (0 until k).filter { block.shards[it] == null }
        val assembled = ByteArray(k * block.shardLen)
        if (missing.isEmpty()) {
            for (i in 0 until k) {
                System.arraycopy(block.shards[i]!!, 0, assembled, i * block.shardLen, block.shardLen)
            }
        } else if (missing.size == 1 && block.shards[k] != null) {
            val miss = missing[0]
            val recovered = block.shards[k]!!.copyOf()
            for (i in 0 until k) {
                if (i != miss) {
                    val src = block.shards[i]!!
                    for (j in recovered.indices) {
                        recovered[j] = (recovered[j].toInt() xor src[j].toInt()).toByte()
                    }
                }
            }
            for (i in 0 until k) {
                val src = if (i == miss) recovered else block.shards[i]!!
                System.arraycopy(src, 0, assembled, i * block.shardLen, block.shardLen)
            }
        } else {
            return null
        }

        blocks.remove(shard.blockId)
        if (assembled.size < 4) return null
        val origLen = ByteBuffer.wrap(assembled, 0, 4).order(ByteOrder.BIG_ENDIAN).int
        if (origLen < 0 || 4 + origLen > assembled.size) return null
        return assembled.copyOfRange(4, 4 + origLen)
    }
}
