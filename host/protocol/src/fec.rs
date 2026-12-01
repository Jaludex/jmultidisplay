use std::collections::{BTreeMap, VecDeque};

pub const FEC_HEADER_SIZE: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FecShard {
    pub block_id: u32,
    pub shard_idx: u16,
    pub data_shards: u16,
    pub data: Vec<u8>,
}

impl FecShard {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(FEC_HEADER_SIZE + self.data.len());
        out.extend_from_slice(&self.block_id.to_be_bytes());
        out.extend_from_slice(&self.shard_idx.to_be_bytes());
        out.extend_from_slice(&self.data_shards.to_be_bytes());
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
        if data_shards == 0 || shard_idx > data_shards {
            return None;
        }
        Some(Self {
            block_id,
            shard_idx,
            data_shards,
            data: buf[FEC_HEADER_SIZE..].to_vec(),
        })
    }
}

/// Codifica `payload` en `data_shards` fragmentos de datos + 1 fragmento de paridad XOR.
pub fn encode_block(block_id: u32, payload: &[u8], data_shards: u16) -> Vec<FecShard> {
    let k = data_shards.max(1) as usize;
    let total_len = 4 + payload.len();
    let shard_len = total_len.div_ceil(k).max(1);

    let mut framed = Vec::with_capacity(k * shard_len);
    framed.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    framed.extend_from_slice(payload);
    framed.resize(k * shard_len, 0);

    let mut parity = vec![0u8; shard_len];
    let mut shards = Vec::with_capacity(k + 1);

    for i in 0..k {
        let chunk = &framed[i * shard_len..(i + 1) * shard_len];
        for (p, b) in parity.iter_mut().zip(chunk.iter()) {
            *p ^= *b;
        }
        shards.push(FecShard {
            block_id,
            shard_idx: i as u16,
            data_shards: k as u16,
            data: chunk.to_vec(),
        });
    }

    shards.push(FecShard {
        block_id,
        shard_idx: k as u16,
        data_shards: k as u16,
        data: parity,
    });
    shards
}

struct PendingBlock {
    data_shards: u16,
    shard_len: usize,
    shards: Vec<Option<Vec<u8>>>,
    received: usize,
}

/// Decodificador XOR-FEC con ventana acotada; recupera cualquier pérdida única por bloque.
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
        if k == 0 || shard.shard_idx as usize > k || shard.data.is_empty() {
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
                    shard_len: shard.data.len(),
                    shards: vec![None; k + 1],
                    received: 0,
                },
            );
        }

        let block = self.blocks.get_mut(&shard.block_id)?;
        if block.data_shards != shard.data_shards || block.shard_len != shard.data.len() {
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

        let missing_data = (0..k).filter(|&i| block.shards[i].is_none()).collect::<Vec<_>>();
        let mut assembled = Vec::with_capacity(k * block.shard_len);

        if missing_data.is_empty() {
            for i in 0..k {
                assembled.extend_from_slice(block.shards[i].as_ref()?);
            }
        } else if missing_data.len() == 1 && block.shards[k].is_some() {
            let miss = missing_data[0];
            let mut recovered = block.shards[k].as_ref()?.clone();
            for i in 0..k {
                if i != miss {
                    let s = block.shards[i].as_ref()?;
                    for (r, b) in recovered.iter_mut().zip(s.iter()) {
                        *r ^= *b;
                    }
                }
            }
            for i in 0..k {
                if i == miss {
                    assembled.extend_from_slice(&recovered);
                } else {
                    assembled.extend_from_slice(block.shards[i].as_ref()?);
                }
            }
        } else {
            return None;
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
}
