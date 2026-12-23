//! Frame-aligned UDP/QUIC datagram framing with systematic Cauchy Reed-Solomon FEC over GF(256).
use crate::packet::Stats;
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const SHARD_PAYLOAD: usize = 1080;
pub const MAX_SHARD_PAYLOAD: usize = 1360;
pub const HEADER_LEN: usize = 16;
pub const KIND_DATA: u8 = 20;
pub const KIND_PARITY: u8 = 21;
pub const KIND_IDR_REQ: u8 = 22;
pub const KIND_RFI_REQ: u8 = 23;
pub const FLAG_KEYFRAME: u8 = 1;
pub const MAX_DATA_SHARDS: usize = 192;
pub const MAX_PARITY_SHARDS: usize = 63;
pub const MAX_BLOCKS: usize = 16;
pub const MAX_FRAME_BYTES: usize = MAX_BLOCKS * MAX_DATA_SHARDS * MAX_SHARD_PAYLOAD;
pub const CODEC_H264: u8 = 1;
pub const CODEC_HEVC: u8 = 2;
pub const CODEC_AV1: u8 = 3;

const MAX_ACTIVE_FRAMES: usize = 8;

struct GfTables {
    exp: [u8; 512],
    log: [u8; 256],
    mul: Box<[[u8; 256]; 256]>,
    lo_tbl: Box<[[u8; 16]; 256]>,
    hi_tbl: Box<[[u8; 16]; 256]>,
}

fn gf() -> &'static GfTables {
    static TABLES: OnceLock<GfTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x: u16 = 1;
        for i in 0..255usize {
            exp[i] = x as u8;
            exp[i + 255] = x as u8;
            log[x as usize] = i as u8;
            x <<= 1;
            if x & 0x100 != 0 {
                x ^= 0x11d;
            }
        }
        exp[510] = exp[0];
        exp[511] = exp[1];
        let mut mul = Box::new([[0u8; 256]; 256]);
        for a in 1..256usize {
            let la = log[a] as usize;
            for b in 1..256usize {
                mul[a][b] = exp[la + log[b] as usize];
            }
        }
        let mut lo_tbl = Box::new([[0u8; 16]; 256]);
        let mut hi_tbl = Box::new([[0u8; 16]; 256]);
        for a in 0..256usize {
            for n in 0..16usize {
                lo_tbl[a][n] = mul[a][n];
                hi_tbl[a][n] = mul[a][n << 4];
            }
        }
        GfTables {
            exp,
            log,
            mul,
            lo_tbl,
            hi_tbl,
        }
    })
}

#[inline]
fn gf_inv(a: u8) -> u8 {
    debug_assert_ne!(a, 0);
    let t = gf();
    t.exp[255 - t.log[a as usize] as usize]
}

#[inline]
fn mul_add_slice_scalar(dst: &mut [u8], src: &[u8], coeff: u8, tables: &GfTables) {
    let row = &tables.mul[coeff as usize];
    for (d, &s) in dst.iter_mut().zip(src.iter()) {
        *d ^= row[s as usize];
    }
}

#[cfg(target_arch = "aarch64")]
#[inline]
unsafe fn mul_add_slice_neon(dst: &mut [u8], src: &[u8], lo: &[u8; 16], hi: &[u8; 16]) {
    use std::arch::aarch64::{
        vandq_u8, vdupq_n_u8, veorq_u8, vld1q_u8, vqtbl1q_u8, vshrq_n_u8, vst1q_u8,
    };
    let len = dst.len().min(src.len());
    let mut i = 0;
    // SAFETY: Caller ensures `dst` and `src` are valid for `len` bytes and NEON is baseline on aarch64.
    unsafe {
        let lo_v = vld1q_u8(lo.as_ptr());
        let hi_v = vld1q_u8(hi.as_ptr());
        let mask = vdupq_n_u8(0x0f);
        while i + 16 <= len {
            let s = vld1q_u8(src.as_ptr().add(i));
            let d = vld1q_u8(dst.as_ptr().add(i));
            let s_lo = vandq_u8(s, mask);
            let s_hi = vshrq_n_u8(s, 4);
            let prod = veorq_u8(vqtbl1q_u8(lo_v, s_lo), vqtbl1q_u8(hi_v, s_hi));
            vst1q_u8(dst.as_mut_ptr().add(i), veorq_u8(d, prod));
            i += 16;
        }
    }
    if i < len {
        for (d, &s) in dst[i..len].iter_mut().zip(src[i..len].iter()) {
            *d ^= lo[(s & 0x0f) as usize] ^ hi[(s >> 4) as usize];
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn mul_add_slice_avx2(dst: &mut [u8], src: &[u8], lo: &[u8; 16], hi: &[u8; 16]) {
    use std::arch::x86_64::{
        __m128i, __m256i, _mm_loadu_si128, _mm256_and_si256, _mm256_broadcastsi128_si256,
        _mm256_loadu_si256, _mm256_set1_epi8, _mm256_shuffle_epi8, _mm256_srli_epi16,
        _mm256_storeu_si256, _mm256_xor_si256,
    };
    let len = dst.len().min(src.len());
    let mut i = 0;
    // SAFETY: Caller verified AVX2 support and slice bounds.
    unsafe {
        let lo_v = _mm256_broadcastsi128_si256(_mm_loadu_si128(lo.as_ptr() as *const __m128i));
        let hi_v = _mm256_broadcastsi128_si256(_mm_loadu_si128(hi.as_ptr() as *const __m128i));
        let mask = _mm256_set1_epi8(0x0f);
        while i + 32 <= len {
            let s = _mm256_loadu_si256(src.as_ptr().add(i) as *const __m256i);
            let d = _mm256_loadu_si256(dst.as_ptr().add(i) as *const __m256i);
            let s_lo = _mm256_and_si256(s, mask);
            let s_hi = _mm256_and_si256(_mm256_srli_epi16(s, 4), mask);
            let prod = _mm256_xor_si256(
                _mm256_shuffle_epi8(lo_v, s_lo),
                _mm256_shuffle_epi8(hi_v, s_hi),
            );
            _mm256_storeu_si256(
                dst.as_mut_ptr().add(i) as *mut __m256i,
                _mm256_xor_si256(d, prod),
            );
            i += 32;
        }
        if i + 16 <= len {
            mul_add_slice_ssse3(&mut dst[i..len], &src[i..len], lo, hi);
            return;
        }
    }
    if i < len {
        for (d, &s) in dst[i..len].iter_mut().zip(src[i..len].iter()) {
            *d ^= lo[(s & 0x0f) as usize] ^ hi[(s >> 4) as usize];
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn mul_add_slice_ssse3(dst: &mut [u8], src: &[u8], lo: &[u8; 16], hi: &[u8; 16]) {
    use std::arch::x86_64::{
        __m128i, _mm_and_si128, _mm_loadu_si128, _mm_set1_epi8, _mm_shuffle_epi8, _mm_srli_epi16,
        _mm_storeu_si128, _mm_xor_si128,
    };
    let len = dst.len().min(src.len());
    let mut i = 0;
    // SAFETY: Caller verified SSSE3 support and valid slice bounds.
    unsafe {
        let lo_v = _mm_loadu_si128(lo.as_ptr() as *const __m128i);
        let hi_v = _mm_loadu_si128(hi.as_ptr() as *const __m128i);
        let mask = _mm_set1_epi8(0x0f);
        while i + 16 <= len {
            let s = _mm_loadu_si128(src.as_ptr().add(i) as *const __m128i);
            let d = _mm_loadu_si128(dst.as_ptr().add(i) as *const __m128i);
            let s_lo = _mm_and_si128(s, mask);
            let s_hi = _mm_and_si128(_mm_srli_epi16(s, 4), mask);
            let prod = _mm_xor_si128(_mm_shuffle_epi8(lo_v, s_lo), _mm_shuffle_epi8(hi_v, s_hi));
            _mm_storeu_si128(
                dst.as_mut_ptr().add(i) as *mut __m128i,
                _mm_xor_si128(d, prod),
            );
            i += 16;
        }
    }
    if i < len {
        for (d, &s) in dst[i..len].iter_mut().zip(src[i..len].iter()) {
            *d ^= lo[(s & 0x0f) as usize] ^ hi[(s >> 4) as usize];
        }
    }
}

#[inline]
fn mul_add_slice(dst: &mut [u8], src: &[u8], coeff: u8, tables: &GfTables) {
    if coeff == 0 {
        return;
    }
    let len = dst.len().min(src.len());
    if len == 0 {
        return;
    }
    if coeff == 1 {
        for (d, &s) in dst[..len].iter_mut().zip(src[..len].iter()) {
            *d ^= s;
        }
        return;
    }
    #[cfg(target_arch = "aarch64")]
    if len >= 16 {
        // SAFETY: NEON is always present on aarch64 and bounds are checked above.
        unsafe {
            mul_add_slice_neon(
                &mut dst[..len],
                &src[..len],
                &tables.lo_tbl[coeff as usize],
                &tables.hi_tbl[coeff as usize],
            );
        }
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if len >= 32 && std::is_x86_feature_detected!("avx2") {
        // SAFETY: Runtime check confirmed AVX2 is available.
        unsafe {
            mul_add_slice_avx2(
                &mut dst[..len],
                &src[..len],
                &tables.lo_tbl[coeff as usize],
                &tables.hi_tbl[coeff as usize],
            );
        }
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if len >= 16 && std::is_x86_feature_detected!("ssse3") {
        // SAFETY: Runtime check confirmed SSSE3 is available.
        unsafe {
            mul_add_slice_ssse3(
                &mut dst[..len],
                &src[..len],
                &tables.lo_tbl[coeff as usize],
                &tables.hi_tbl[coeff as usize],
            );
        }
        return;
    }
    mul_add_slice_scalar(&mut dst[..len], &src[..len], coeff, tables);
}

#[inline]
fn cauchy_entry(k: usize, parity_row: usize, col: usize) -> u8 {
    gf_inv(((k + parity_row) ^ col) as u8)
}

fn parity_count(k: usize, fec_percent: u8, keyframe: bool) -> usize {
    if fec_percent == 0 {
        return 0;
    }
    let eff = usize::from(if keyframe {
        fec_percent.max(25)
    } else {
        fec_percent
    });
    let min_p = if keyframe { 3 } else { 1 };
    (k * eff)
        .div_ceil(100)
        .max(min_p)
        .min(MAX_PARITY_SHARDS)
        .min(255 - k)
}

pub fn encode_idr_request(last_good_frame_id: u32) -> [u8; 5] {
    let mut p = [0u8; 5];
    p[..4].copy_from_slice(&last_good_frame_id.to_be_bytes());
    p[4] = KIND_IDR_REQ;
    p
}

pub fn decode_idr_request(p: &[u8]) -> Option<u32> {
    if p.len() == 5 && p[4] == KIND_IDR_REQ {
        Some(u32::from_be_bytes([p[0], p[1], p[2], p[3]]))
    } else {
        None
    }
}

pub fn encode_rfi_request(first_bad_frame_id: u32, last_bad_frame_id: u32) -> [u8; 9] {
    let mut p = [0u8; 9];
    p[..4].copy_from_slice(&first_bad_frame_id.to_be_bytes());
    p[4..8].copy_from_slice(&last_bad_frame_id.to_be_bytes());
    p[8] = KIND_RFI_REQ;
    p
}

pub fn decode_rfi_request(p: &[u8]) -> Option<(u32, u32)> {
    if p.len() == 9 && p[8] == KIND_RFI_REQ {
        let first = u32::from_be_bytes([p[0], p[1], p[2], p[3]]);
        let last = u32::from_be_bytes([p[4], p[5], p[6], p[7]]);
        Some((first, last))
    } else {
        None
    }
}

#[derive(Clone, Debug, Default)]
pub struct DrainRecovery {
    pub frames: Vec<DecodedFrame>,
    pub request_idr: bool,
    pub request_rfi: Option<(u32, u32)>,
}

#[derive(Clone, Debug)]
pub struct DecodedFrame {
    pub frame_id: u32,
    pub codec_id: u8,
    pub keyframe: bool,
    pub data: Vec<u8>,
}

pub struct FrameSender {
    next_frame_id: u32,
    fec_percent: u8,
    shard_payload: usize,
    parity_bufs: Vec<Vec<u8>>,
    padded: Vec<u8>,
}

impl Default for FrameSender {
    fn default() -> Self {
        Self::new(6)
    }
}

impl FrameSender {
    pub fn new(fec_percent: u8) -> Self {
        Self::with_shard_payload(fec_percent, SHARD_PAYLOAD)
    }

    pub fn with_shard_payload(fec_percent: u8, shard_payload: usize) -> Self {
        Self {
            next_frame_id: 0,
            fec_percent: fec_percent.clamp(4, 35),
            shard_payload: shard_payload.clamp(600, MAX_SHARD_PAYLOAD),
            parity_bufs: Vec::new(),
            padded: Vec::new(),
        }
    }

    pub fn set_fec_percent(&mut self, pct: u8) {
        self.fec_percent = pct.clamp(4, 35);
    }

    pub fn shard_payload(&self) -> usize {
        self.shard_payload
    }

    pub fn set_shard_payload(&mut self, shard_payload: usize) {
        self.shard_payload = shard_payload.clamp(600, MAX_SHARD_PAYLOAD);
    }

    pub fn fec_percent(&self) -> u8 {
        self.fec_percent
    }

    pub fn frame_count(&self) -> u32 {
        self.next_frame_id
    }

    /// Accounts for an encoded frame that was not sent, so ids keep matching the encoder's count.
    pub fn skip_frame(&mut self) {
        self.next_frame_id = self.next_frame_id.wrapping_add(1);
    }

    pub fn max_frame_bytes(&self) -> usize {
        MAX_BLOCKS * MAX_DATA_SHARDS * self.shard_payload
    }

    pub fn encode_frame(&mut self, codec_id: u8, keyframe: bool, frame: &[u8]) -> Vec<Vec<u8>> {
        assert!(
            matches!(codec_id, CODEC_H264 | CODEC_HEVC | CODEC_AV1),
            "invalid codec_id"
        );
        let limit = self.max_frame_bytes();
        assert!(
            !frame.is_empty() && frame.len() <= limit,
            "invalid frame length {} (max {})",
            frame.len(),
            limit
        );
        let frame_id = self.next_frame_id;
        self.next_frame_id = self.next_frame_id.wrapping_add(1);
        let flags = if keyframe { FLAG_KEYFRAME } else { 0 };
        let max_block_bytes = MAX_DATA_SHARDS * self.shard_payload;
        let block_count = frame.len().div_ceil(max_block_bytes);
        let tables = gf();
        let mut per_block: Vec<Vec<Vec<u8>>> = Vec::with_capacity(block_count);
        let mut total_pkts = 0usize;
        for (block_idx, block_data) in frame.chunks(max_block_bytes).enumerate() {
            let k = block_data.len().div_ceil(self.shard_payload);
            let shard_len = block_data.len().div_ceil(k);
            let last_shard_len = block_data.len() - (k - 1) * shard_len;
            let p = parity_count(k, self.fec_percent, keyframe);
            let blocks_byte = ((block_idx as u8) << 4) | ((block_count - 1) as u8 & 0x0f);
            if self.parity_bufs.len() < p {
                self.parity_bufs.resize_with(p, Vec::new);
            }
            for pbuf in &mut self.parity_bufs[..p] {
                pbuf.clear();
                pbuf.resize(shard_len, 0);
            }

            let mut block_pkts = Vec::with_capacity(k + p);
            for s in 0..k {
                let start = s * shard_len;
                let len = if s + 1 == k {
                    last_shard_len
                } else {
                    shard_len
                };
                let slice = &block_data[start..start + len];
                let mut pkt = Vec::with_capacity(HEADER_LEN + len);
                pkt.extend_from_slice(&frame_id.to_be_bytes());
                pkt.push(KIND_DATA);
                pkt.push(flags);
                pkt.push(codec_id);
                pkt.push(blocks_byte);
                pkt.push(s as u8);
                pkt.push(k as u8);
                pkt.push(p as u8);
                pkt.push(0);
                pkt.extend_from_slice(&(shard_len as u16).to_be_bytes());
                pkt.extend_from_slice(&(last_shard_len as u16).to_be_bytes());
                pkt.extend_from_slice(slice);
                block_pkts.push(pkt);

                let src = if len == shard_len {
                    slice
                } else {
                    self.padded.clear();
                    self.padded.resize(shard_len, 0);
                    self.padded[..len].copy_from_slice(slice);
                    &self.padded
                };
                for (r, pbuf) in self.parity_bufs[..p].iter_mut().enumerate() {
                    mul_add_slice(pbuf, src, cauchy_entry(k, r, s), tables);
                }
            }
            for (r, pbuf) in self.parity_bufs[..p].iter().enumerate() {
                let mut pkt = Vec::with_capacity(HEADER_LEN + shard_len);
                pkt.extend_from_slice(&frame_id.to_be_bytes());
                pkt.push(KIND_PARITY);
                pkt.push(flags);
                pkt.push(codec_id);
                pkt.push(blocks_byte);
                pkt.push((k + r) as u8);
                pkt.push(k as u8);
                pkt.push(p as u8);
                pkt.push(0);
                pkt.extend_from_slice(&(shard_len as u16).to_be_bytes());
                pkt.extend_from_slice(&(last_shard_len as u16).to_be_bytes());
                pkt.extend_from_slice(pbuf);
                block_pkts.push(pkt);
            }
            total_pkts += block_pkts.len();
            per_block.push(block_pkts);
        }
        if per_block.len() == 1 {
            return per_block.pop().unwrap();
        }
        // Round-robin interleave multi-block frames so contiguous UDP burst loss
        // spreads across independent RS-FEC blocks instead of overwhelming one block.
        let mut iters: Vec<_> = per_block.into_iter().map(Vec::into_iter).collect();
        let mut out = Vec::with_capacity(total_pkts);
        loop {
            let mut progressed = false;
            for it in &mut iters {
                if let Some(pkt) = it.next() {
                    out.push(pkt);
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
        out
    }
}

struct BlockState {
    k: usize,
    p: usize,
    shard_len: usize,
    last_shard_len: usize,
    shards: Vec<Option<Vec<u8>>>,
    received: usize,
    assembled: Option<Vec<u8>>,
}

impl BlockState {
    fn new(k: usize, p: usize, shard_len: usize, last_shard_len: usize) -> Self {
        Self {
            k,
            p,
            shard_len,
            last_shard_len,
            shards: vec![None; k + p],
            received: 0,
            assembled: None,
        }
    }

    fn matches(&self, k: usize, p: usize, shard_len: usize, last_shard_len: usize) -> bool {
        self.k == k
            && self.p == p
            && self.shard_len == shard_len
            && self.last_shard_len == last_shard_len
    }

    fn insert(&mut self, idx: usize, payload: &[u8]) -> (bool, u32) {
        if self.assembled.is_some() || self.shards[idx].is_some() {
            return (false, 0);
        }
        let mut buf = Vec::with_capacity(self.shard_len);
        buf.extend_from_slice(payload);
        buf.resize(self.shard_len, 0);
        self.shards[idx] = Some(buf);
        self.received += 1;
        if self.received >= self.k {
            let (ok, recovered) = self.assemble();
            return (ok, recovered);
        }
        (false, 0)
    }

    fn assemble(&mut self) -> (bool, u32) {
        let k = self.k;
        let shard_len = self.shard_len;
        let total_len = (k - 1) * shard_len + self.last_shard_len;
        let all_data = (0..k).all(|i| self.shards[i].is_some());
        if all_data {
            let mut out = Vec::with_capacity(total_len);
            for s in 0..k {
                let len = if s + 1 == k {
                    self.last_shard_len
                } else {
                    shard_len
                };
                out.extend_from_slice(&self.shards[s].as_ref().unwrap()[..len]);
            }
            self.assembled = Some(out);
            self.shards.clear();
            return (true, 0);
        }

        let mut missing_data = Vec::new();
        for s in 0..k {
            if self.shards[s].is_none() {
                missing_data.push(s);
            }
        }
        let m = missing_data.len();
        if m == 0 {
            return (false, 0);
        }
        let mut parity_rows = Vec::with_capacity(m);
        for pr in 0..self.p {
            if self.shards[k + pr].is_some() {
                parity_rows.push(pr);
                if parity_rows.len() == m {
                    break;
                }
            }
        }
        if parity_rows.len() < m {
            return (false, 0);
        }

        let tables = gf();

        // Fast path for the overwhelmingly common single-erasure case (m == 1):
        // zero matrix allocation and zero Gauss-Jordan elimination.
        if m == 1 {
            let missing_s = missing_data[0];
            let pr = parity_rows[0];
            let miss_len = if missing_s + 1 == k {
                self.last_shard_len
            } else {
                shard_len
            };
            let mut syndrome = self.shards[k + pr].as_ref().unwrap()[..miss_len].to_vec();
            for s in 0..k {
                if let Some(existing) = self.shards[s].as_ref() {
                    let coeff = cauchy_entry(k, pr, s);
                    mul_add_slice(&mut syndrome, &existing[..miss_len], coeff, tables);
                }
            }
            let inv_a = gf_inv(cauchy_entry(k, pr, missing_s));
            let mut out = Vec::with_capacity(total_len);
            for s in 0..k {
                let len = if s + 1 == k {
                    self.last_shard_len
                } else {
                    shard_len
                };
                if let Some(existing) = self.shards[s].as_ref() {
                    out.extend_from_slice(&existing[..len]);
                } else if inv_a == 1 {
                    out.extend_from_slice(&syndrome[..len]);
                } else {
                    let start = out.len();
                    out.resize(start + len, 0);
                    mul_add_slice(
                        &mut out[start..start + len],
                        &syndrome[..len],
                        inv_a,
                        tables,
                    );
                }
            }
            self.assembled = Some(out);
            self.shards.clear();
            return (true, 1);
        }

        // General erasure-only solver: subtract known data shards from m parity rows,
        // then invert only the m x m missing-data Cauchy submatrix (m <= 63 << k).
        let work_len = if missing_data.iter().all(|&s| s + 1 == k) {
            self.last_shard_len
        } else {
            shard_len
        };
        let mut syndromes: Vec<Vec<u8>> = parity_rows
            .iter()
            .map(|&pr| self.shards[k + pr].as_ref().unwrap()[..work_len].to_vec())
            .collect();
        for s in 0..k {
            if let Some(existing) = self.shards[s].as_ref() {
                let src = &existing[..work_len];
                for (row, &pr) in parity_rows.iter().enumerate() {
                    let coeff = cauchy_entry(k, pr, s);
                    mul_add_slice(&mut syndromes[row], src, coeff, tables);
                }
            }
        }

        let stride = m * 2;
        let mut mat = vec![0u8; m * stride];
        for (row, &pr) in parity_rows.iter().enumerate() {
            let row_off = row * stride;
            for (col, &ms) in missing_data.iter().enumerate() {
                mat[row_off + col] = cauchy_entry(k, pr, ms);
            }
            mat[row_off + m + row] = 1;
        }
        if !invert_gf256_flat(&mut mat, m, tables) {
            return (false, 0);
        }

        let mut out = Vec::with_capacity(total_len);
        let mut miss_pos = 0usize;
        for s in 0..k {
            let len = if s + 1 == k {
                self.last_shard_len
            } else {
                shard_len
            };
            if let Some(existing) = self.shards[s].as_ref() {
                out.extend_from_slice(&existing[..len]);
            } else {
                debug_assert_eq!(missing_data[miss_pos], s);
                let inv_row = &mat[miss_pos * stride + m..miss_pos * stride + stride];
                let start = out.len();
                out.resize(start + len, 0);
                let dst = &mut out[start..start + len];
                for (r, &coeff) in inv_row.iter().enumerate() {
                    if coeff != 0 {
                        mul_add_slice(dst, &syndromes[r][..len], coeff, tables);
                    }
                }
                miss_pos += 1;
            }
        }
        self.assembled = Some(out);
        self.shards.clear();
        (true, m as u32)
    }
}

fn invert_gf256_flat(mat: &mut [u8], m: usize, tables: &GfTables) -> bool {
    let stride = m * 2;
    for col in 0..m {
        let Some(pivot_row) = (col..m).find(|&r| mat[r * stride + col] != 0) else {
            return false;
        };
        if pivot_row != col {
            let a_start = col * stride;
            let b_start = pivot_row * stride;
            let (head, tail) = mat.split_at_mut(b_start);
            head[a_start..a_start + stride].swap_with_slice(&mut tail[..stride]);
        }
        let pivot_start = col * stride;
        let inv_pivot = gf_inv(mat[pivot_start + col]);
        if inv_pivot != 1 {
            let row_vals = &tables.mul[inv_pivot as usize];
            for v in &mut mat[pivot_start + col..pivot_start + stride] {
                *v = row_vals[*v as usize];
            }
        }
        let (above, from_pivot) = mat.split_at_mut(pivot_start);
        let (pivot_row_slice, below) = from_pivot.split_at_mut(stride);
        let pivot = &pivot_row_slice[col..stride];
        for row in above.chunks_exact_mut(stride) {
            let factor = row[col];
            if factor != 0 {
                mul_add_slice(&mut row[col..stride], pivot, factor, tables);
            }
        }
        for row in below.chunks_exact_mut(stride) {
            let factor = row[col];
            if factor != 0 {
                mul_add_slice(&mut row[col..stride], pivot, factor, tables);
            }
        }
    }
    true
}

struct FrameState {
    codec_id: u8,
    keyframe: bool,
    block_count: usize,
    blocks: Vec<Option<BlockState>>,
    blocks_done: usize,
    first_seen_ms: u64,
    last_shard_ms: u64,
}

impl FrameState {
    fn complete(&self) -> bool {
        self.blocks_done == self.block_count
    }

    fn take_frame(&mut self) -> Vec<u8> {
        let total: usize = self
            .blocks
            .iter()
            .filter_map(|b| b.as_ref()?.assembled.as_ref().map(Vec::len))
            .sum();
        let mut out = Vec::with_capacity(total);
        for b in &mut self.blocks {
            if let Some(bs) = b.as_mut()
                && let Some(data) = bs.assembled.take()
            {
                out.extend_from_slice(&data);
            }
        }
        out
    }
}

#[derive(Default)]
pub struct FrameReceiver {
    pub stats: Stats,
    frames: BTreeMap<u32, FrameState>,
    last_delivered: Option<u32>,
    need_idr: bool,
    last_idr_req_ms: Option<u64>,
    last_rfi_req_ms: Option<u64>,
    min_request_gap_ms: u64,
}

impl FrameReceiver {
    pub fn last_delivered(&self) -> u32 {
        self.last_delivered.unwrap_or(0)
    }

    pub fn need_idr(&self) -> bool {
        self.need_idr
    }

    /// Something is still open: a frame not delivered yet or a keyframe not received.
    pub fn pending(&self) -> bool {
        self.need_idr || !self.frames.is_empty()
    }

    pub fn push(&mut self, pkt: &[u8], now_ms: u64) -> bool {
        if pkt.len() < HEADER_LEN {
            return false;
        }
        let frame_id = u32::from_be_bytes([pkt[0], pkt[1], pkt[2], pkt[3]]);
        let kind = pkt[4];
        let flags = pkt[5];
        let codec_id = pkt[6];
        let blocks_byte = pkt[7];
        let shard_idx = usize::from(pkt[8]);
        let k = usize::from(pkt[9]);
        let p = usize::from(pkt[10]);
        let reserved = pkt[11];
        let shard_len = usize::from(u16::from_be_bytes([pkt[12], pkt[13]]));
        let last_shard_len = usize::from(u16::from_be_bytes([pkt[14], pkt[15]]));
        let block_idx = usize::from(blocks_byte >> 4);
        let block_count = usize::from(blocks_byte & 0x0f) + 1;

        if reserved != 0
            || !matches!(kind, KIND_DATA | KIND_PARITY)
            || flags & !FLAG_KEYFRAME != 0
            || !matches!(codec_id, CODEC_H264 | CODEC_HEVC | CODEC_AV1)
            || block_count == 0
            || block_count > MAX_BLOCKS
            || block_idx >= block_count
            || k == 0
            || k > MAX_DATA_SHARDS
            || p > MAX_PARITY_SHARDS
            || k + p > 255
            || shard_len == 0
            || shard_len > MAX_SHARD_PAYLOAD
            || last_shard_len == 0
            || last_shard_len > shard_len
        {
            return false;
        }
        let payload = &pkt[HEADER_LEN..];
        let expected_len = match kind {
            KIND_DATA if shard_idx < k => {
                if shard_idx + 1 == k {
                    last_shard_len
                } else {
                    shard_len
                }
            }
            KIND_PARITY if shard_idx >= k && shard_idx < k + p => shard_len,
            _ => return false,
        };
        if payload.len() != expected_len {
            return false;
        }

        let keyframe = flags & FLAG_KEYFRAME != 0;
        if let Some(last) = self.last_delivered {
            let diff = frame_id.wrapping_sub(last) as i32;
            if diff <= 0 {
                if kind == KIND_DATA {
                    self.stats.late += 1;
                }
                return false;
            }
            if diff > 64 {
                if keyframe && diff <= 1_000_000 {
                    if !self.frames.contains_key(&frame_id) {
                        self.frames
                            .retain(|&k, _| (frame_id.wrapping_sub(k) as i32) <= 64);
                    }
                } else if !keyframe {
                    self.need_idr = true;
                    self.frames.clear();
                    return false;
                } else {
                    return false;
                }
            }
        }
        // Frames sent right behind the awaited keyframe can overtake its last shards: they are kept.
        if self.need_idr
            && !keyframe
            && !self
                .frames
                .iter()
                .any(|(&id, f)| f.keyframe && Self::wrap_order(id, frame_id).is_lt())
        {
            return false;
        }

        if !self.frames.contains_key(&frame_id) && self.frames.len() >= MAX_ACTIVE_FRAMES {
            // Evict oldest frame by wrap-aware ordering.
            let oldest = self
                .frames
                .keys()
                .copied()
                .min_by(|a, b| Self::wrap_order(*a, *b));
            if let Some(old_id) = oldest
                && let Some(old) = self.frames.remove(&old_id)
                && !old.complete()
            {
                self.stats.lost += 1;
                if !keyframe {
                    self.need_idr = true;
                }
            }
        }

        let state = self.frames.entry(frame_id).or_insert_with(|| FrameState {
            codec_id,
            keyframe,
            block_count,
            blocks: (0..block_count).map(|_| None).collect(),
            blocks_done: 0,
            first_seen_ms: now_ms,
            last_shard_ms: now_ms,
        });
        if state.codec_id != codec_id
            || state.keyframe != keyframe
            || state.block_count != block_count
        {
            return false;
        }
        state.last_shard_ms = now_ms;
        let slot = &mut state.blocks[block_idx];
        let block = slot.get_or_insert_with(|| BlockState::new(k, p, shard_len, last_shard_len));
        if !block.matches(k, p, shard_len, last_shard_len) {
            return false;
        }
        let (finished, recovered) = block.insert(shard_idx, payload);
        self.stats.recovered += recovered;
        if finished {
            state.blocks_done += 1;
        }
        true
    }

    pub fn has_deliverable_frame(&self) -> bool {
        if self.last_delivered.is_none() || self.need_idr {
            return self.frames.values().any(|f| f.keyframe && f.complete());
        }
        let expected = self.last_delivered.unwrap().wrapping_add(1);
        if self.frames.get(&expected).is_some_and(FrameState::complete) {
            return true;
        }
        self.frames.values().any(|f| f.keyframe && f.complete())
    }

    fn wrap_order(a: u32, b: u32) -> std::cmp::Ordering {
        let d = a.wrapping_sub(b) as i32;
        d.cmp(&0)
    }

    fn sorted_ids_stack(&self) -> ([u32; MAX_ACTIVE_FRAMES], usize) {
        let mut ids = [0u32; MAX_ACTIVE_FRAMES];
        let mut len = 0usize;
        for &id in self.frames.keys() {
            if len < MAX_ACTIVE_FRAMES {
                ids[len] = id;
                len += 1;
            }
        }
        ids[..len].sort_by(|a, b| Self::wrap_order(*a, *b));
        (ids, len)
    }

    fn drop_through(&mut self, id: u32, count_lost: bool) {
        let mut to_drop = [0u32; MAX_ACTIVE_FRAMES];
        let mut len = 0usize;
        for &k in self.frames.keys() {
            if (k.wrapping_sub(id) as i32) <= 0 && len < MAX_ACTIVE_FRAMES {
                to_drop[len] = k;
                len += 1;
            }
        }
        for &k in &to_drop[..len] {
            if let Some(st) = self.frames.remove(&k)
                && count_lost
                && !st.complete()
            {
                self.stats.lost += 1;
            }
        }
    }

    /// Stops delivery until a keyframe, because what comes next depends on a frame that is gone.
    /// A keyframe already on its way stays, along with what follows it. Returns the frames lost.
    fn break_chain(&mut self) -> u32 {
        let kept_from = self
            .frames
            .iter()
            .filter(|(_, f)| f.keyframe)
            .map(|(&id, _)| id)
            .min_by(|a, b| Self::wrap_order(*a, *b));
        let mut lost = 0;
        self.frames.retain(|&id, f| {
            let keep = kept_from.is_some_and(|kf| Self::wrap_order(id, kf).is_ge());
            lost += u32::from(!keep && !f.complete());
            keep
        });
        self.need_idr = true;
        lost
    }

    /// The decoder lost its place. Returns true when a keyframe has to be requested.
    pub fn force_idr(&mut self, now_ms: u64, rtt_ms: u64) -> bool {
        self.break_chain();
        self.request_idr(now_ms, rtt_ms)
    }

    /// The player cannot take more frames. Nothing is requested here: a keyframe is only useful
    /// once there is room for it, and a player that keeps stalling must not flood the link.
    pub fn backlogged(&mut self) {
        self.break_chain();
        self.min_request_gap_ms = 500;
    }

    /// A keyframe whose shards keep coming already answers the request: asking again would put
    /// another large frame behind it.
    fn keyframe_arriving(&self, now_ms: u64, rtt_ms: u64) -> bool {
        // Large keyframes (~750-850 KB at 2880x1808) legitimately take 70-120 ms on WAN links.
        let too_old = rtt_ms.saturating_mul(4).clamp(200, 450);
        self.frames.values().any(|f| {
            f.keyframe
                && !f.complete()
                && now_ms.saturating_sub(f.last_shard_ms) < 30
                && now_ms.saturating_sub(f.first_seen_ms) < too_old
        })
    }

    /// The only gate for keyframe requests, whatever noticed the problem.
    pub fn request_idr(&mut self, now_ms: u64, rtt_ms: u64) -> bool {
        if self.keyframe_arriving(now_ms, rtt_ms) {
            return false;
        }
        let cooldown = rtt_ms
            .saturating_mul(2)
            .max(150)
            .max(self.min_request_gap_ms);
        if self
            .last_idr_req_ms
            .is_none_or(|prev| now_ms.saturating_sub(prev) >= cooldown)
        {
            self.last_idr_req_ms = Some(now_ms);
            self.stats.nacks += 1;
            true
        } else {
            false
        }
    }

    fn maybe_request_rfi(&mut self, now_ms: u64, rtt_ms: u64) -> bool {
        let cooldown = rtt_ms.max(80);
        if self
            .last_rfi_req_ms
            .is_none_or(|prev| now_ms.saturating_sub(prev) >= cooldown)
        {
            self.last_rfi_req_ms = Some(now_ms);
            self.stats.nacks += 1;
            true
        } else {
            false
        }
    }

    pub fn drain(&mut self, now_ms: u64, rtt_ms: u64) -> (Vec<DecodedFrame>, bool) {
        let r = self.drain_with_rfi(now_ms, rtt_ms, false);
        (r.frames, r.request_idr)
    }

    pub fn drain_with_rfi(&mut self, now_ms: u64, rtt_ms: u64, rfi_enabled: bool) -> DrainRecovery {
        let mut out = Vec::new();
        let mut request_idr = false;
        let mut request_rfi = None;
        let gap_deadline = (rtt_ms / 4).clamp(8, 25);
        let shard_quiet = (gap_deadline / 2).clamp(6, 15);
        let max_wait = (gap_deadline * 2).max(25);

        if self.last_delivered.is_none() || self.need_idr {
            let (ids_buf, ids_len) = self.sorted_ids_stack();
            let ids = &ids_buf[..ids_len];
            let best_kf = ids.iter().rev().copied().find(|id| {
                self.frames
                    .get(id)
                    .is_some_and(|f| f.keyframe && f.complete())
            });
            if let Some(kf_id) = best_kf {
                if let Some(mut st) = self.frames.remove(&kf_id) {
                    let data = st.take_frame();
                    self.stats.delivered += 1;
                    self.stats.bytes += data.len() as u64;
                    out.push(DecodedFrame {
                        frame_id: kf_id,
                        codec_id: st.codec_id,
                        keyframe: true,
                        data,
                    });
                    self.last_delivered = Some(kf_id);
                    self.need_idr = false;
                    self.min_request_gap_ms = 0;
                    self.drop_through(kf_id, false);
                }
            } else if self.need_idr || ids.iter().any(|id| self.frames[id].keyframe) {
                request_idr = self.request_idr(now_ms, rtt_ms);
            } else if self
                .frames
                .values()
                .any(|f| now_ms.saturating_sub(f.first_seen_ms) >= gap_deadline.max(20))
            {
                // At startup, other frames arrived and the first keyframe did not.
                request_idr = self.request_idr(now_ms, rtt_ms);
            }
            if self.need_idr || self.last_delivered.is_none() {
                return DrainRecovery {
                    frames: out,
                    request_idr,
                    request_rfi,
                };
            }
        }

        loop {
            let expected = self.last_delivered.unwrap().wrapping_add(1);
            if self.frames.get(&expected).is_some_and(FrameState::complete) {
                let mut st = self.frames.remove(&expected).unwrap();
                let data = st.take_frame();
                self.stats.delivered += 1;
                self.stats.bytes += data.len() as u64;
                out.push(DecodedFrame {
                    frame_id: expected,
                    codec_id: st.codec_id,
                    keyframe: st.keyframe,
                    data,
                });
                self.last_delivered = Some(expected);
                continue;
            }

            let (ids_buf, ids_len) = self.sorted_ids_stack();
            let ids = &ids_buf[..ids_len];
            let Some(&first_id) = ids.first() else {
                break;
            };
            let newest_complete_kf = ids.iter().rev().copied().find(|id| {
                self.frames
                    .get(id)
                    .is_some_and(|f| f.keyframe && f.complete())
            });
            let has_newer_complete = ids
                .iter()
                .any(|id| *id != expected && self.frames.get(id).is_some_and(FrameState::complete));
            let first = self.frames.get(&first_id).unwrap();
            let wait_age = now_ms.saturating_sub(first.first_seen_ms);
            let idle_age = now_ms.saturating_sub(first.last_shard_ms);
            let expected_missing_entirely = first_id != expected;
            let timed_out_for_newer = if expected_missing_entirely {
                wait_age >= gap_deadline
            } else {
                (wait_age >= gap_deadline && idle_age >= shard_quiet) || wait_age >= max_wait
            };

            if let Some(kf_id) = newest_complete_kf
                && (expected_missing_entirely || timed_out_for_newer)
            {
                let mut st = self.frames.remove(&kf_id).unwrap();
                let data = st.take_frame();
                self.drop_through(kf_id, true);
                self.stats.delivered += 1;
                self.stats.bytes += data.len() as u64;
                out.push(DecodedFrame {
                    frame_id: kf_id,
                    codec_id: st.codec_id,
                    keyframe: true,
                    data,
                });
                self.last_delivered = Some(kf_id);
                continue;
            }

            if (has_newer_complete && timed_out_for_newer)
                || (idle_age >= (gap_deadline * 3).max(60))
            {
                let newest_id = *ids.last().unwrap();
                let gap = newest_id.wrapping_sub(expected) as i32;
                if rfi_enabled && (0..=8).contains(&gap) && self.maybe_request_rfi(now_ms, rtt_ms) {
                    request_rfi = Some((expected, newest_id));
                    let mut id = expected;
                    loop {
                        if let Some(mut st) = self.frames.remove(&id) {
                            if st.complete() {
                                let data = st.take_frame();
                                self.stats.delivered += 1;
                                self.stats.bytes += data.len() as u64;
                                out.push(DecodedFrame {
                                    frame_id: id,
                                    codec_id: st.codec_id,
                                    keyframe: st.keyframe,
                                    data,
                                });
                            } else {
                                self.stats.lost += 1;
                            }
                        } else {
                            self.stats.lost += 1;
                        }
                        if id == newest_id {
                            break;
                        }
                        id = id.wrapping_add(1);
                    }
                    self.last_delivered = Some(newest_id);
                    break;
                }

                self.stats.lost += self.break_chain().max(1);
                request_idr = self.request_idr(now_ms, rtt_ms);
            }
            break;
        }
        DrainRecovery {
            frames: out,
            request_idr,
            request_rfi,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_payload(len: usize, seed: u8) -> Vec<u8> {
        (0..len)
            .map(|i| seed.wrapping_mul(37).wrapping_add((i * 13 + i / 7) as u8))
            .collect()
    }

    #[test]
    fn roundtrip_and_rs_recovery_across_sizes() {
        for (len, keyframe, seed) in [
            (1, true, 1),
            (50, false, 2),
            (1080, false, 3),
            (1081, false, 4),
            (5 * 1080 - 17, false, 5),
            (19 * 1080 + 3, true, 6),
            (100 * 1080 - 500, false, 7),
            (192 * 1080, true, 8),
            (300_000, true, 9),
        ] {
            let payload = make_payload(len, seed);
            let mut rx = FrameReceiver::default();
            // Seed with a keyframe if testing a non-keyframe.
            if !keyframe {
                let mut seed_tx = FrameSender::new(15);
                let kf_pkts = seed_tx.encode_frame(CODEC_HEVC, true, &make_payload(64, 99));
                for p in kf_pkts {
                    rx.push(&p, 0);
                }
                let (kf, _) = rx.drain(0, 20);
                assert_eq!(kf.len(), 1);
                // Re-encode target as frame_id = 1.
                let pkts = seed_tx.encode_frame(CODEC_HEVC, false, &payload);
                // Group packets by block and drop exactly P shards from each block.
                let mut by_block: BTreeMap<u8, Vec<Vec<u8>>> = BTreeMap::new();
                for p in pkts {
                    by_block.entry(p[7] >> 4).or_default().push(p);
                }
                for (_, mut group) in by_block {
                    let p_cnt = group[0][10] as usize;
                    assert!(p_cnt >= 1);
                    // Drop mixed data + parity shards up to p_cnt.
                    group.drain(0..p_cnt.min(group.len()));
                    for pkt in group.into_iter().rev() {
                        assert!(rx.push(&pkt, 10));
                    }
                }
                let (out, idr) = rx.drain(10, 20);
                assert!(!idr, "len={len} requested IDR unexpectedly");
                assert_eq!(out.len(), 1, "len={len}");
                assert_eq!(out[0].data, payload, "len={len}");
                assert!(rx.stats.recovered > 0, "len={len}");
            } else {
                let mut tx = FrameSender::new(15);
                let pkts = tx.encode_frame(CODEC_HEVC, true, &payload);
                let mut by_block: BTreeMap<u8, Vec<Vec<u8>>> = BTreeMap::new();
                for p in pkts {
                    by_block.entry(p[7] >> 4).or_default().push(p);
                }
                for (_, mut group) in by_block {
                    let p_cnt = group[0][10] as usize;
                    assert!(p_cnt >= 2, "keyframe must have >= 2 parity shards");
                    // Drop first p_cnt data shards.
                    group.drain(0..p_cnt);
                    for pkt in group.into_iter().rev() {
                        assert!(rx.push(&pkt, 10));
                    }
                }
                let (out, idr) = rx.drain(10, 20);
                assert!(!idr);
                assert_eq!(out.len(), 1);
                assert_eq!(out[0].data, payload);
                assert!(rx.stats.recovered > 0);
            }
        }
    }

    #[test]
    fn reordering_recovers_and_unrecoverable_triggers_idr() {
        let mut tx = FrameSender::new(15);
        let mut rx = FrameReceiver::default();
        let f0 = make_payload(1200, 1);
        let f1 = make_payload(5400, 2);
        let f2 = make_payload(1200, 3);
        let f3 = make_payload(2400, 4);

        for p in tx.encode_frame(CODEC_H264, true, &f0) {
            rx.push(&p, 0);
        }
        assert_eq!(rx.drain(0, 40).0[0].data, f0);

        // Deliver f2 before f1 completes (drop p_cnt + 1 shards temporarily); within gap_deadline (10ms at rtt=40ms) no IDR requested.
        let p1 = tx.encode_frame(CODEC_H264, false, &f1);
        let p2 = tx.encode_frame(CODEC_H264, false, &f2);
        let p_cnt1 = p1[0][10] as usize;
        for p in &p2 {
            rx.push(p, 5);
        }
        for p in &p1[p_cnt1 + 1..] {
            rx.push(p, 5);
        }
        let (out, idr) = rx.drain(8, 40);
        assert!(out.is_empty() && !idr);
        // Missing shard arrives before gap_deadline: both f1 (recovered) and f2 deliver cleanly!
        rx.push(&p1[0], 9);
        let (out_ok, idr_ok) = rx.drain(9, 40);
        assert!(!idr_ok && out_ok.len() == 2 && out_ok[0].data == f1 && out_ok[1].data == f2);
        // Dropping > P shards from f1 and passing gap_deadline triggers IDR.
        let mut rx2 = FrameReceiver::default();
        let mut tx2 = FrameSender::new(15);
        for p in tx2.encode_frame(CODEC_H264, true, &f0) {
            rx2.push(&p, 0);
        }
        rx2.drain(0, 40);
        let p1b = tx2.encode_frame(CODEC_H264, false, &f1);
        let p2b = tx2.encode_frame(CODEC_H264, false, &f2);
        let p_cnt = p1b[0][10] as usize;
        // Lose p_cnt + 1 shards of f1.
        for p in &p1b[p_cnt + 1..] {
            rx2.push(p, 5);
        }
        for p in &p2b {
            rx2.push(p, 6);
        }
        let (out2, idr2) = rx2.drain(20, 40);
        assert!(out2.is_empty() && idr2 && rx2.need_idr());
        assert_eq!(rx2.stats.lost, 1);
        assert_eq!(rx2.stats.nacks, 1);

        // Non-keyframe dropped while waiting for IDR.
        let p3_non_kf = tx2.encode_frame(CODEC_H264, false, &f3);
        for p in &p3_non_kf {
            assert!(!rx2.push(p, 25));
        }
        // Recovery keyframe clears need_idr immediately.
        let p4_kf = tx2.encode_frame(CODEC_H264, true, &f3);
        for p in &p4_kf {
            assert!(rx2.push(p, 30));
        }
        let (out4, idr4) = rx2.drain(30, 40);
        assert!(!idr4 && !rx2.need_idr() && out4.len() == 1 && out4[0].data == f3);
    }

    #[test]
    fn rejects_malformed_headers_and_idr_wire_codec() {
        let mut rx = FrameReceiver::default();
        assert!(!rx.push(&[], 0));
        assert!(!rx.push(&[0u8; 15], 0));
        let mut bad = [0u8; HEADER_LEN + 10];
        bad[4] = KIND_DATA;
        bad[6] = CODEC_HEVC;
        bad[9] = 1;
        bad[10] = 0;
        bad[11] = 1; // reserved != 0
        bad[13] = 10;
        bad[15] = 10;
        assert!(!rx.push(&bad, 0));
        bad[11] = 0;
        bad[6] = 9; // invalid codec
        assert!(!rx.push(&bad, 0));
        bad[6] = CODEC_HEVC;
        assert!(rx.push(&bad, 0));

        let idr = encode_idr_request(0x1234_5678);
        assert_eq!(decode_idr_request(&idr), Some(0x1234_5678));
        assert_eq!(decode_idr_request(&idr[..4]), None);
    }

    #[test]
    fn redundant_parity_after_delivery_does_not_increment_late() {
        let mut tx = FrameSender::new(20);
        let mut rx = FrameReceiver::default();
        let payload = make_payload(8 * SHARD_PAYLOAD, 7);
        let pkts = tx.encode_frame(CODEC_HEVC, true, &payload);
        let data_pkts: Vec<&Vec<u8>> = pkts.iter().filter(|p| p[4] == KIND_DATA).collect();
        let parity_pkts: Vec<&Vec<u8>> = pkts.iter().filter(|p| p[4] == KIND_PARITY).collect();
        assert!(!parity_pkts.is_empty());
        for p in &data_pkts {
            assert!(rx.push(p, 0));
        }
        let (out, idr) = rx.drain(0, 50);
        assert!(!idr && out.len() == 1 && out[0].data == payload);
        for p in &parity_pkts {
            assert!(!rx.push(p, 2));
        }
        assert_eq!(rx.stats.late, 0);
        assert!(!rx.push(data_pkts[0], 3));
        assert_eq!(rx.stats.late, 1);
    }

    #[test]
    fn simd_mul_add_matches_scalar_for_all_coeffs_and_lengths() {
        let tables = gf();
        for len in [1usize, 7, 15, 16, 17, 31, 32, 33, 48, 63, 64, 1080, 1360] {
            let src = make_payload(len, 23);
            let base_dst = make_payload(len, 91);
            for coeff in 0u8..=255 {
                let mut simd_dst = base_dst.clone();
                let mut scalar_dst = base_dst.clone();
                mul_add_slice(&mut simd_dst, &src, coeff, tables);
                if coeff != 0 {
                    mul_add_slice_scalar(&mut scalar_dst, &src, coeff, tables);
                }
                assert_eq!(simd_dst, scalar_dst, "len={len} coeff={coeff}");
            }
        }
    }

    #[test]
    fn adaptive_shard_payload_roundtrip_at_max_mtu() {
        let payload = make_payload(12 * 1360 - 73, 41);
        let mut tx = FrameSender::with_shard_payload(6, MAX_SHARD_PAYLOAD);
        assert_eq!(tx.shard_payload(), MAX_SHARD_PAYLOAD);
        let mut rx = FrameReceiver::default();
        let pkts = tx.encode_frame(CODEC_HEVC, true, &payload);
        let p_cnt = pkts[0][10] as usize;
        assert!(p_cnt >= 2);
        for p in &pkts[p_cnt..] {
            assert!(rx.push(p, 0));
        }
        let (frames, idr) = rx.drain(0, 20);
        assert!(!idr && frames.len() == 1 && frames[0].data == payload);
    }

    #[test]
    fn rfi_codec_and_drain_recovery_behavior() {
        let wire = encode_rfi_request(11, 14);
        assert_eq!(decode_rfi_request(&wire), Some((11, 14)));
        assert_eq!(decode_rfi_request(&wire[..8]), None);
        assert_eq!(decode_idr_request(&wire), None);

        // Short loss (1-2 frames): drain_with_rfi emits RFI and delivers subsequent frames without need_idr.
        let mut tx = FrameSender::new(15);
        let mut rx = FrameReceiver::default();
        let f0 = make_payload(1200, 1);
        let f1 = make_payload(5400, 2);
        let f2 = make_payload(1200, 3);
        let f3 = make_payload(1200, 4);
        for p in tx.encode_frame(CODEC_HEVC, true, &f0) {
            rx.push(&p, 0);
        }
        assert_eq!(rx.drain_with_rfi(0, 40, true).frames.len(), 1);
        let p1 = tx.encode_frame(CODEC_HEVC, false, &f1);
        let p2 = tx.encode_frame(CODEC_HEVC, false, &f2);
        let p3 = tx.encode_frame(CODEC_HEVC, false, &f3);
        let p_cnt = p1[0][10] as usize;
        // Lose > P shards of frame 1; deliver frames 2 and 3 intact.
        for p in &p1[p_cnt + 1..] {
            rx.push(p, 5);
        }
        for p in &p2 {
            rx.push(p, 6);
        }
        for p in &p3 {
            rx.push(p, 7);
        }
        let rec = rx.drain_with_rfi(20, 40, true);
        assert!(!rec.request_idr);
        assert!(!rx.need_idr());
        assert_eq!(rec.request_rfi, Some((1, 3)));
        assert_eq!(rec.frames.len(), 2);
        assert_eq!(rec.frames[0].data, f2);
        assert_eq!(rec.frames[1].data, f3);
        assert!(rx.stats.lost > 0);

        // Large gap (> 8 frames): falls back to IDR.
        let mut tx_big = FrameSender::new(15);
        let mut rx_big = FrameReceiver::default();
        for p in tx_big.encode_frame(CODEC_HEVC, true, &f0) {
            rx_big.push(&p, 0);
        }
        rx_big.drain_with_rfi(0, 40, true);
        for _ in 1..=10 {
            let _ = tx_big.encode_frame(CODEC_HEVC, false, &f1);
        }
        let p11 = tx_big.encode_frame(CODEC_HEVC, false, &f2);
        for p in &p11 {
            rx_big.push(p, 5);
        }
        let rec_big = rx_big.drain_with_rfi(30, 40, true);
        assert!(rec_big.request_rfi.is_none());
        assert!(rec_big.request_idr);
        assert!(rx_big.need_idr());
    }

    /// Delivers a keyframe, loses the next frame and returns what the sender emits afterwards.
    fn broken_chain() -> (FrameSender, FrameReceiver) {
        let (mut tx, mut rx) = (FrameSender::new(15), FrameReceiver::default());
        for p in tx.encode_frame(CODEC_HEVC, true, &make_payload(1200, 1)) {
            rx.push(&p, 0);
        }
        assert_eq!(rx.drain(0, 40).0.len(), 1);
        let _ = tx.encode_frame(CODEC_HEVC, false, &make_payload(1200, 2));
        for p in tx.encode_frame(CODEC_HEVC, false, &make_payload(1200, 3)) {
            rx.push(&p, 1);
        }
        let (out, idr) = rx.drain(30, 40);
        assert!(out.is_empty() && idr && rx.need_idr());
        (tx, rx)
    }

    #[test]
    fn keyframe_on_its_way_is_not_requested_again() {
        let (mut tx, mut rx) = broken_chain();
        let key = tx.encode_frame(CODEC_HEVC, true, &make_payload(60_000, 4));
        let half = key.len() / 2;
        for (i, p) in key[..half].iter().enumerate() {
            rx.push(p, 180 + i as u64);
        }
        let last = 180 + half as u64 - 1;
        assert!(!rx.drain(last + 20, 40).1, "shards still arriving");
        assert!(
            !rx.request_idr(last + 20, 40),
            "watchdog uses the same gate"
        );
        assert!(!rx.force_idr(last + 20, 40), "decoder alert keeps the key");
        assert!(rx.drain(last + 30, 40).1, "shards stopped");
        for p in &key[half..] {
            rx.push(p, last + 40);
        }
        let (out, idr) = rx.drain(last + 40, 40);
        assert!(!idr && !rx.need_idr() && out.len() == 1 && out[0].keyframe);
    }

    #[test]
    fn frames_behind_an_unfinished_keyframe_are_kept() {
        let (mut tx, mut rx) = broken_chain();
        let key = tx.encode_frame(CODEC_HEVC, true, &make_payload(20_000, 4));
        let next = tx.encode_frame(CODEC_HEVC, false, &make_payload(1200, 5));
        let (late, early) = key.split_at(6);
        for p in early.iter().chain(&next) {
            rx.push(p, 200);
        }
        assert!(rx.drain(201, 40).0.is_empty());
        for p in late {
            rx.push(p, 202);
        }
        let (out, idr) = rx.drain(202, 40);
        assert!(!idr && !rx.need_idr());
        assert_eq!(
            out.iter().map(|f| f.keyframe).collect::<Vec<_>>(),
            [true, false]
        );
    }

    #[test]
    fn full_player_queue_waits_and_spaces_requests() {
        let (mut tx, mut rx) = broken_chain();
        for p in tx.encode_frame(CODEC_HEVC, true, &make_payload(1200, 4)) {
            rx.push(&p, 100);
        }
        // Held while there is no room, then delivered whole.
        rx.backlogged();
        assert!(rx.has_deliverable_frame());
        assert_eq!(rx.drain(300, 40).0.len(), 1);
        for p in tx.encode_frame(CODEC_HEVC, false, &make_payload(1200, 5)) {
            rx.push(&p, 301);
        }
        rx.backlogged();
        assert!(rx.need_idr() && !rx.has_deliverable_frame());
        assert!(rx.drain(600, 40).1);
        assert!(!rx.drain(1_000, 40).1, "at least 500 ms apart");
        assert!(rx.drain(1_100, 40).1);
    }

    #[test]
    fn interleaved_multiblock_recovers_consecutive_burst_drop() {
        let mut tx = FrameSender::with_shard_payload(12, MAX_SHARD_PAYLOAD);
        let payload = make_payload(
            MAX_DATA_SHARDS * MAX_SHARD_PAYLOAD + 40 * MAX_SHARD_PAYLOAD,
            77,
        );
        let pkts = tx.encode_frame(CODEC_HEVC, true, &payload);
        let block_count = usize::from(pkts[0][7] & 0x0f) + 1;
        assert_eq!(block_count, 2);
        // Verify round-robin interleaving places blocks 0 and 1 back-to-back.
        assert_eq!(pkts[0][7] >> 4, 0);
        assert_eq!(pkts[1][7] >> 4, 1);
        let p0 = usize::from(pkts[0][10]);
        let p1 = usize::from(pkts[1][10]);
        let burst = block_count * p0.min(p1);
        assert!(burst >= 4);
        let start = pkts.len() / 3;
        let mut rx = FrameReceiver::default();
        for (idx, pkt) in pkts.iter().enumerate() {
            if idx >= start && idx < start + burst {
                continue;
            }
            assert!(rx.push(pkt, 10));
        }
        let (frames, idr) = rx.drain(10, 40);
        assert!(!idr && frames.len() == 1 && frames[0].data == payload);
        assert_eq!(rx.stats.lost, 0);
        assert!(rx.stats.recovered >= p0.min(p1) as u32);
    }

    #[test]
    fn keyframe_recovers_after_large_frame_id_jump() {
        let mut tx = FrameSender::new(15);
        let mut rx = FrameReceiver::default();
        let f0 = make_payload(1200, 1);
        for p in tx.encode_frame(CODEC_HEVC, true, &f0) {
            assert!(rx.push(&p, 0));
        }
        let (out0, _) = rx.drain(0, 40);
        assert_eq!(out0.len(), 1);
        for _ in 0..100 {
            let _ = tx.encode_frame(CODEC_HEVC, false, &f0);
        }
        let kf_payload = make_payload(4800, 42);
        let kf_pkts = tx.encode_frame(CODEC_HEVC, true, &kf_payload);
        assert!(kf_pkts[0][10] >= 3, "keyframe must have >= 3 parity shards");
        for p in &kf_pkts {
            assert!(rx.push(p, 2000));
        }
        let (out1, idr) = rx.drain(2000, 40);
        assert!(!idr && !rx.need_idr());
        assert_eq!(out1.len(), 1);
        assert_eq!(out1[0].data, kf_payload);
    }

    #[test]
    fn non_keyframe_large_jump_triggers_idr_instead_of_deadlock() {
        let mut tx = FrameSender::new(15);
        let mut rx = FrameReceiver::default();
        let f0 = make_payload(1200, 1);
        for p in tx.encode_frame(CODEC_HEVC, true, &f0) {
            assert!(rx.push(&p, 0));
        }
        rx.drain(0, 40);
        for _ in 0..80 {
            let _ = tx.encode_frame(CODEC_HEVC, false, &f0);
        }
        let p_jump = tx.encode_frame(CODEC_HEVC, false, &f0);
        assert!(!rx.push(&p_jump[0], 1500));
        assert!(rx.need_idr());
        let (_, idr) = rx.drain(1500, 40);
        assert!(idr);
        let kf_payload = make_payload(2400, 9);
        for p in tx.encode_frame(CODEC_HEVC, true, &kf_payload) {
            assert!(rx.push(&p, 1560));
        }
        let (out, idr_after) = rx.drain(1560, 40);
        assert!(!idr_after && !rx.need_idr() && out.len() == 1 && out[0].data == kf_payload);
        assert!(rx.force_idr(2000, 40));
        assert!(rx.need_idr());
    }

    #[test]
    fn max_frame_bytes_matches_shard_payload_without_panic() {
        let mut tx_max = FrameSender::with_shard_payload(6, MAX_SHARD_PAYLOAD);
        assert_eq!(
            tx_max.max_frame_bytes(),
            MAX_BLOCKS * MAX_DATA_SHARDS * MAX_SHARD_PAYLOAD
        );
        assert_eq!(tx_max.max_frame_bytes(), MAX_FRAME_BYTES);
        // Frame larger than old SHARD_PAYLOAD limit (3_317_760) must encode cleanly at MAX_SHARD_PAYLOAD.
        let large = make_payload(MAX_BLOCKS * MAX_DATA_SHARDS * SHARD_PAYLOAD + 4096, 55);
        assert!(large.len() <= tx_max.max_frame_bytes());
        let pkts = tx_max.encode_frame(CODEC_HEVC, true, &large);
        let mut rx = FrameReceiver::default();
        for p in &pkts {
            assert!(rx.push(p, 0));
        }
        let (out, idr) = rx.drain(0, 20);
        assert!(!idr && out.len() == 1 && out[0].data == large);

        let tx_small = FrameSender::with_shard_payload(6, 600);
        assert_eq!(
            tx_small.max_frame_bytes(),
            MAX_BLOCKS * MAX_DATA_SHARDS * 600
        );
        assert!(tx_small.max_frame_bytes() < MAX_FRAME_BYTES);
    }

    #[test]
    fn erasure_only_recovery_k192_single_and_multi() {
        // Exercise k = MAX_DATA_SHARDS (192) with partial final shard for m = 1, 2, 8, 16 erasures.
        let payload = make_payload(191 * SHARD_PAYLOAD + 777, 13);
        for missing_count in [1usize, 2, 8, 16] {
            let mut tx = FrameSender::new(15);
            let pkts = tx.encode_frame(CODEC_HEVC, true, &payload);
            let k = usize::from(pkts[0][9]);
            let p_cnt = usize::from(pkts[0][10]);
            assert_eq!(k, MAX_DATA_SHARDS);
            assert!(p_cnt >= missing_count);

            // Drop missing_count data shards including the partial final shard (k - 1),
            // and drop 1 parity shard so non-zero parity row indices are also exercised.
            let mut drop_set = std::collections::HashSet::new();
            drop_set.insert(k - 1);
            for i in 1..missing_count {
                drop_set.insert((i * 11) % (k - 1));
            }
            if p_cnt > missing_count {
                drop_set.insert(k); // skip parity row 0
            }

            let mut rx = FrameReceiver::default();
            for pkt in &pkts {
                let idx = usize::from(pkt[8]);
                if drop_set.contains(&idx) {
                    continue;
                }
                assert!(rx.push(pkt, 0));
            }
            assert!(rx.has_deliverable_frame());
            let (out, idr) = rx.drain(0, 57);
            assert!(!idr, "m={missing_count} triggered unexpected IDR");
            assert_eq!(out.len(), 1, "m={missing_count}");
            assert_eq!(out[0].data, payload, "m={missing_count} payload mismatch");
            assert_eq!(
                rx.stats.recovered, missing_count as u32,
                "m={missing_count} recovered count"
            );
        }
    }

    #[test]
    fn startup_keyframe_streaming_does_not_trigger_spurious_idr() {
        let mut tx = FrameSender::new(10);
        let kf = make_payload(120 * SHARD_PAYLOAD, 71);
        let pkts = tx.encode_frame(CODEC_H264, true, &kf);
        let mut rx = FrameReceiver::default();

        // Feed k data shards steadily over 95 ms at 57 ms RTT (simulating a paced ~800 KB initial keyframe over WAN).
        let k = usize::from(pkts[0][9]);
        for (i, pkt) in pkts.iter().take(k).enumerate() {
            let t_ms = ((i * 95) / k) as u64;
            assert!(rx.push(pkt, t_ms));
            if i + 1 < k {
                assert!(!rx.has_deliverable_frame());
                let rec = rx.drain_with_rfi(t_ms, 57, false);
                assert!(
                    !rec.request_idr,
                    "spurious startup IDR at shard {i}/{k} t={t_ms}ms"
                );
            }
        }
        assert!(rx.has_deliverable_frame());
        let rec = rx.drain_with_rfi(95, 57, false);
        assert!(!rec.request_idr);
        assert_eq!(rec.frames.len(), 1);
        assert_eq!(rec.frames[0].data, kf);
        assert_eq!(rx.stats.nacks, 0);

        // Conversely, if startup keyframe genuinely stalls (no shards for >= 30 ms), request IDR.
        let mut rx_stall = FrameReceiver::default();
        assert!(rx_stall.push(&pkts[0], 0));
        assert!(!rx_stall.drain_with_rfi(15, 57, false).request_idr);
        assert!(rx_stall.drain_with_rfi(35, 57, false).request_idr);
        assert_eq!(rx_stall.stats.nacks, 1);
    }

    #[test]
    fn active_frame_with_arriving_shards_not_aborted_prematurely() {
        let mut tx = FrameSender::new(10);
        let mut rx = FrameReceiver::default();
        let f0 = make_payload(1200, 1);
        let f1 = make_payload(30 * SHARD_PAYLOAD, 2);
        let f2 = make_payload(1200, 3);

        for p in tx.encode_frame(CODEC_H264, true, &f0) {
            rx.push(&p, 0);
        }
        assert_eq!(rx.drain(0, 57).0.len(), 1);

        let p1 = tx.encode_frame(CODEC_H264, false, &f1);
        let p2 = tx.encode_frame(CODEC_H264, false, &f2);
        let k1 = usize::from(p1[0][9]);

        // Shards of f1 arrive over t=0..16 ms; tiny f2 completes at t=14 ms.
        // At t=14 ms, wait_age == gap_deadline (14 ms) but last_shard_ms == 13 (idle=1 ms < 7 ms),
        // so f1 must NOT be declared lost prematurely (no lost=1, no late=8).
        for p in &p1[..k1 - 8] {
            assert!(rx.push(p, 0));
        }
        assert!(rx.push(&p1[k1 - 8], 13));
        for p in &p2 {
            assert!(rx.push(p, 14));
        }
        assert!(!rx.has_deliverable_frame());
        let mid = rx.drain_with_rfi(14, 57, false);
        assert!(mid.frames.is_empty() && !mid.request_idr && !rx.need_idr());
        assert_eq!(rx.stats.lost, 0);

        // Remaining shards of f1 arrive at t=16 ms -> both f1 and f2 deliver cleanly!
        for p in &p1[k1 - 7..k1] {
            assert!(rx.push(p, 16));
        }
        assert!(rx.has_deliverable_frame());
        let done = rx.drain_with_rfi(16, 57, false);
        assert!(!done.request_idr);
        assert_eq!(done.frames.len(), 2);
        assert_eq!(done.frames[0].data, f1);
        assert_eq!(done.frames[1].data, f2);
        assert_eq!((rx.stats.lost, rx.stats.late, rx.stats.nacks), (0, 0, 0));
    }
}
