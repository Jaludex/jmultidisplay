use std::collections::{BTreeMap, VecDeque};

pub const FEC_HEADER_SIZE: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FecShard {
    pub block_id: u32,
    pub shard_idx: u16,
    pub data_shards: u16,
    pub parity_shards: u16,
    pub data: Vec<u8>,
}

impl FecShard {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(FEC_HEADER_SIZE + self.data.len());
        out.extend_from_slice(&self.block_id.to_be_bytes());
        out.extend_from_slice(&self.shard_idx.to_be_bytes());
        out.extend_from_slice(&self.data_shards.to_be_bytes());
        out.extend_from_slice(&self.parity_shards.to_be_bytes());
        out.extend_from_slice(&self.data);
        out
    }

    pub fn decode(buf: &[u8]) -> Option<Self> {
        if buf.len() < FEC_HEADER_SIZE {
            return None;
        }
        let block_id = u32::from_be_bytes(buf[0..4].try_into().ok()?);
        let shard_idx = u16::from_be_bytes(buf[4..6].try_into().ok()?);
        let data_shards = u16::from_be_bytes(buf[6..8].try_into().ok()?);
        let parity_shards = u16::from_be_bytes(buf[8..10].try_into().ok()?);
        let total = data_shards.checked_add(parity_shards)?;
        if data_shards == 0 || parity_shards == 0 || shard_idx >= total {
            return None;
        }
        Some(Self {
            block_id,
            shard_idx,
            data_shards,
            parity_shards,
            data: buf[FEC_HEADER_SIZE..].to_vec(),
        })
    }
}

/// Codifica `payload` en `data_shards` fragmentos de datos + `parity_shards` fragmentos
/// de paridad XOR intercalados (soporta ráfagas consecutivas de hasta `parity_shards` pérdidas).
pub fn encode_block_interleaved(
    block_id: u32,
    payload: &[u8],
    data_shards: u16,
    parity_shards: u16,
) -> Vec<FecShard> {
    let k = data_shards.max(1) as usize;
    let p = (parity_shards.max(1) as usize).min(k);
    let total_len = 4 + payload.len();
    let shard_len = total_len.div_ceil(k).max(1);

    let mut framed = Vec::with_capacity(k * shard_len);
    framed.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    framed.extend_from_slice(payload);
    framed.resize(k * shard_len, 0);

    let mut parities = vec![vec![0u8; shard_len]; p];
    let mut shards = Vec::with_capacity(k + p);

    for i in 0..k {
        let chunk = &framed[i * shard_len..(i + 1) * shard_len];
        for (par, b) in parities[i % p].iter_mut().zip(chunk.iter()) {
            *par ^= *b;
        }
        shards.push(FecShard {
            block_id,
            shard_idx: i as u16,
            data_shards: k as u16,
            parity_shards: p as u16,
            data: chunk.to_vec(),
        });
    }

    for (s, parity) in parities.into_iter().enumerate() {
        shards.push(FecShard {
            block_id,
            shard_idx: (k + s) as u16,
            data_shards: k as u16,
            parity_shards: p as u16,
            data: parity,
        });
    }
    shards
}

/// Codifica `payload` en `data_shards` fragmentos de datos + 1 fragmento de paridad XOR.
pub fn encode_block(block_id: u32, payload: &[u8], data_shards: u16) -> Vec<FecShard> {
    encode_block_interleaved(block_id, payload, data_shards, 1)
}

struct PendingBlock {
    data_shards: u16,
    parity_shards: u16,
    shard_len: usize,
    shards: Vec<Option<Vec<u8>>>,
    received: usize,
}

/// Decodificador XOR-FEC intercalado con ventana acotada.
pub struct FecDecoder {
    max_blocks: usize,
    blocks: BTreeMap<u32, PendingBlock>,
    order: VecDeque<u32>,
}

impl FecDecoder {
    pub fn new(max_blocks: usize) -> Self {
        Self {
            max_blocks: max_blocks.max(2),
            blocks: BTreeMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn push_shard(&mut self, shard: FecShard) -> Option<Vec<u8>> {
        let k = shard.data_shards as usize;
        let p = shard.parity_shards as usize;
        let total = k.checked_add(p)?;
        if k == 0 || p == 0 || (shard.shard_idx as usize) >= total || shard.data.is_empty() {
            return None;
        }
        if !self.blocks.contains_key(&shard.block_id) {
            if self.order.len() >= self.max_blocks {
                if let Some(old) = self.order.pop_front() {
                    self.blocks.remove(&old);
                }
            }
            self.order.push_back(shard.block_id);
            self.blocks.insert(
                shard.block_id,
                PendingBlock {
                    data_shards: shard.data_shards,
                    parity_shards: shard.parity_shards,
                    shard_len: shard.data.len(),
                    shards: vec![None; total],
                    received: 0,
                },
            );
        }

        let block = self.blocks.get_mut(&shard.block_id)?;
        if block.data_shards != shard.data_shards
            || block.parity_shards != shard.parity_shards
            || block.shard_len != shard.data.len()
        {
            return None;
        }
        let idx = shard.shard_idx as usize;
        if block.shards[idx].is_none() {
            block.shards[idx] = Some(shard.data);
            block.received += 1;
        }
        if block.received < k {
            return None;
        }

        // Verifica primero que todos los stripes s in 0..p sean reconstruibles.
        for s in 0..p {
            let mut missing = 0usize;
            for i in (s..k).step_by(p) {
                if block.shards[i].is_none() {
                    missing += 1;
                }
            }
            if missing > 1 || (missing == 1 && block.shards[k + s].is_none()) {
                return None;
            }
        }

        let mut recovered_slots: Vec<Option<Vec<u8>>> = vec![None; k];
        for s in 0..p {
            let mut miss_idx = None;
            for i in (s..k).step_by(p) {
                if block.shards[i].is_none() {
                    miss_idx = Some(i);
                }
            }
            if let Some(miss) = miss_idx {
                let mut rec = block.shards[k + s].as_ref()?.clone();
                for j in (s..k).step_by(p) {
                    if j != miss {
                        let part = block.shards[j].as_ref()?;
                        for (r, b) in rec.iter_mut().zip(part.iter()) {
                            *r ^= *b;
                        }
                    }
                }
                recovered_slots[miss] = Some(rec);
            }
        }

        let mut assembled = Vec::with_capacity(k * block.shard_len);
        for i in 0..k {
            if let Some(ref data) = block.shards[i] {
                assembled.extend_from_slice(data);
            } else {
                assembled.extend_from_slice(recovered_slots[i].as_ref()?);
            }
        }

        self.blocks.remove(&shard.block_id);
        if assembled.len() < 4 {
            return None;
        }
        let orig_len = u32::from_be_bytes(assembled[0..4].try_into().ok()?) as usize;
        if 4 + orig_len > assembled.len() {
            return None;
        }
        Some(assembled[4..4 + orig_len].to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_any_single_lost_shard_and_handles_out_of_order() {
        let payload: Vec<u8> = (0..503).map(|i| (i * 31 % 251) as u8).collect();
        let shards = encode_block(42, &payload, 4);
        assert_eq!(shards.len(), 5);

        // Prueba pérdida de cada índice (0..=4) y entrega desordenada.
        for drop_idx in 0..shards.len() {
            let mut dec = FecDecoder::new(8);
            let mut out = None;
            for (idx, s) in shards.iter().enumerate().rev() {
                if idx == drop_idx {
                    continue;
                }
                let wire = s.encode();
                let decoded_shard = FecShard::decode(&wire).unwrap();
                if let Some(res) = dec.push_shard(decoded_shard) {
                    out = Some(res);
                }
            }
            assert_eq!(out.as_deref(), Some(payload.as_slice()), "drop_idx={drop_idx}");
        }
    }

    #[test]
    fn multi_loss_does_not_corrupt_or_panic() {
        let payload = b"frame-payload-for-fec-multi-loss".to_vec();
        let shards = encode_block(7, &payload, 4);
        let mut dec = FecDecoder::new(4);
        assert_eq!(dec.push_shard(shards[0].clone()), None);
        assert_eq!(dec.push_shard(shards[2].clone()), None);
        assert_eq!(dec.push_shard(shards[4].clone()), None);
    }

    #[test]
    fn interleaved_fec_recovers_four_consecutive_losses() {
        let payload: Vec<u8> = (0..13_500).map(|i| ((i * 29 + 7) % 253) as u8).collect();
        let shards = encode_block_interleaved(99, &payload, 12, 4);
        assert_eq!(shards.len(), 16);

        let mut dec = FecDecoder::new(4);
        let mut out = None;
        // Simula pérdida en ráfaga de 4 datagramas consecutivos (#3, #4, #5, #6).
        for (idx, s) in shards.into_iter().enumerate() {
            if (3..=6).contains(&idx) {
                continue;
            }
            let wire = s.encode();
            if let Some(res) = dec.push_shard(FecShard::decode(&wire).unwrap()) {
                out = Some(res);
            }
        }
        assert_eq!(out.as_deref(), Some(payload.as_slice()));
    }
}
