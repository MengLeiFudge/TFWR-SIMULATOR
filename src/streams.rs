//! Engine-internal random streams. No prediction/state API is exposed to scripts.
//! Crop entropy is shared at refill boundaries, matching the headless fixture's
//! single provider; simulation streams remain SHA-derived System.Random streams.
use crate::{numeric::mono_i32, random::MonoRandom};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    sync::{Arc, Mutex},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamError {
    InvalidRange,
    InvalidBufferSize,
    Allocation,
    Entropy(String),
    ReplayExhausted,
    Poisoned,
}
impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for StreamError {}
pub type Result<T> = std::result::Result<T, StreamError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntropyKind {
    NativeOs,
    SeededSurrogate { seed: i32 },
    Replay,
}
/// Native entropy is generated in blocks this large (whole 64-byte blocks).
const NATIVE_POOL_BYTES: usize = 4096;

/// Generator for native entropy: one OS read keys a ChaCha8 stream (the
/// generator behind `rand`'s ChaCha8Rng), so blocks need no system call and
/// no kernel copy.
struct NativeGenerator {
    key: [u32; 8],
    counter: u64,
    nonce: [u32; 2],
}
impl NativeGenerator {
    fn from_os() -> Result<Self> {
        let mut bytes = [0_u8; 32];
        getrandom::fill(&mut bytes).map_err(|error| StreamError::Entropy(error.to_string()))?;
        let mut key = [0_u32; 8];
        for (word, chunk) in key.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*chunk);
        }
        Ok(Self {
            key,
            counter: 0,
            nonce: [0; 2],
        })
    }
    /// The next 64-byte block.
    fn block<const ROUNDS: usize>(&mut self, output: &mut [u8; 64]) {
        let initial = [
            0x6170_7865,
            0x3320_646e,
            0x7962_2d32,
            0x6b20_6574,
            self.key[0],
            self.key[1],
            self.key[2],
            self.key[3],
            self.key[4],
            self.key[5],
            self.key[6],
            self.key[7],
            self.counter as u32,
            (self.counter >> 32) as u32,
            self.nonce[0],
            self.nonce[1],
        ];
        self.counter = self.counter.wrapping_add(1);
        let [
            mut x0,
            mut x1,
            mut x2,
            mut x3,
            mut x4,
            mut x5,
            mut x6,
            mut x7,
            mut x8,
            mut x9,
            mut x10,
            mut x11,
            mut x12,
            mut x13,
            mut x14,
            mut x15,
        ] = initial;
        macro_rules! quarter {
            ($a:ident, $b:ident, $c:ident, $d:ident) => {
                $a = $a.wrapping_add($b);
                $d = ($d ^ $a).rotate_left(16);
                $c = $c.wrapping_add($d);
                $b = ($b ^ $c).rotate_left(12);
                $a = $a.wrapping_add($b);
                $d = ($d ^ $a).rotate_left(8);
                $c = $c.wrapping_add($d);
                $b = ($b ^ $c).rotate_left(7);
            };
        }
        for _ in 0..ROUNDS / 2 {
            quarter!(x0, x4, x8, x12);
            quarter!(x1, x5, x9, x13);
            quarter!(x2, x6, x10, x14);
            quarter!(x3, x7, x11, x15);
            quarter!(x0, x5, x10, x15);
            quarter!(x1, x6, x11, x12);
            quarter!(x2, x7, x8, x13);
            quarter!(x3, x4, x9, x14);
        }
        let words = [
            x0, x1, x2, x3, x4, x5, x6, x7, x8, x9, x10, x11, x12, x13, x14, x15,
        ];
        for ((bytes, word), start) in output
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(words)
            .zip(initial)
        {
            *bytes = word.wrapping_add(start).to_le_bytes();
        }
    }
    fn fill(&mut self, output: &mut [u8]) {
        let (blocks, rest) = output.as_chunks_mut::<64>();
        for block in blocks {
            self.block::<8>(block);
        }
        if !rest.is_empty() {
            let mut block = [0_u8; 64];
            self.block::<8>(&mut block);
            rest.copy_from_slice(&block[..rest.len()]);
        }
    }
}

enum EntropyState {
    NativeOs {
        pool: Vec<u8>,
        position: usize,
        generator: Option<Box<NativeGenerator>>,
    },
    Seeded(Box<MonoRandom>),
    Replay {
        bytes: Vec<u8>,
        position: usize,
    },
}
struct EntropyInner {
    state: EntropyState,
    filled: u64,
    refills: u64,
}
#[derive(Clone)]
pub struct Entropy {
    kind: EntropyKind,
    inner: Arc<Mutex<EntropyInner>>,
}
impl fmt::Debug for Entropy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entropy")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}
impl Entropy {
    fn new(kind: EntropyKind, state: EntropyState) -> Self {
        Self {
            kind,
            inner: Arc::new(Mutex::new(EntropyInner {
                state,
                filled: 0,
                refills: 0,
            })),
        }
    }
    pub fn native() -> Self {
        Self::new(
            EntropyKind::NativeOs,
            EntropyState::NativeOs {
                pool: vec![],
                position: 0,
                generator: None,
            },
        )
    }
    pub fn seeded(seed: i32) -> Self {
        Self::new(
            EntropyKind::SeededSurrogate { seed },
            EntropyState::Seeded(Box::new(MonoRandom::new(seed))),
        )
    }
    pub fn replay(bytes: Vec<u8>) -> Self {
        Self::new(
            EntropyKind::Replay,
            EntropyState::Replay { bytes, position: 0 },
        )
    }
    pub fn kind(&self) -> &EntropyKind {
        &self.kind
    }
    pub fn counters(&self) -> Result<(u64, u64)> {
        let state = self.inner.lock().map_err(|_| StreamError::Poisoned)?;
        Ok((state.filled, state.refills))
    }
    pub fn fill(&self, output: &mut [u8]) -> Result<()> {
        let mut inner = self.inner.lock().map_err(|_| StreamError::Poisoned)?;
        match &mut inner.state {
            EntropyState::NativeOs {
                pool,
                position,
                generator,
            } => {
                let generator = match generator {
                    Some(generator) => generator,
                    None => generator.insert(Box::new(NativeGenerator::from_os()?)),
                };
                // Leftover pool bytes first, whole blocks straight into the
                // output, and a fresh pool for any tail.
                let take = output.len().min(pool.len() - *position);
                let (head, rest) = output.split_at_mut(take);
                head.copy_from_slice(&pool[*position..*position + take]);
                *position += take;
                let (blocks, tail) = rest.as_chunks_mut::<64>();
                for block in blocks {
                    generator.block::<8>(block);
                }
                if !tail.is_empty() {
                    pool.resize(NATIVE_POOL_BYTES, 0);
                    generator.fill(pool);
                    tail.copy_from_slice(&pool[..tail.len()]);
                    *position = tail.len();
                }
            }
            EntropyState::Seeded(random) => random.fill_bytes(output),
            EntropyState::Replay { bytes, position } => {
                let end = position
                    .checked_add(output.len())
                    .ok_or(StreamError::ReplayExhausted)?;
                let source = bytes
                    .get(*position..end)
                    .ok_or(StreamError::ReplayExhausted)?;
                output.copy_from_slice(source);
                *position = end;
            }
        }
        inner.filled = inner.filled.wrapping_add(output.len() as u64);
        inner.refills = inner.refills.wrapping_add(1);
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct CryptoSnapshot {
    pub buffer: Vec<u8>,
    pub position: usize,
    pub salt_state: u64,
    pub instance: i32,
    pub salt: i32,
}
#[derive(Clone)]
pub struct BufferedCrypto {
    buffer: Vec<u8>,
    position: usize,
    salt_state: u64,
    instance: i32,
    salt: i32,
    entropy: Entropy,
}
impl fmt::Debug for BufferedCrypto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BufferedCrypto")
            .field("position", &self.position)
            .field("instance", &self.instance)
            .field("entropy", &self.entropy)
            .finish_non_exhaustive()
    }
}
impl BufferedCrypto {
    pub fn new(salt: i32, buffer_bytes: i32, instance: i32, entropy: Entropy) -> Result<Self> {
        if buffer_bytes > 2_147_483_640 {
            return Err(StreamError::InvalidBufferSize);
        }
        let length = ((buffer_bytes.max(8) + 7) & !7) as usize;
        let mut buffer = Vec::new();
        buffer
            .try_reserve_exact(length)
            .map_err(|_| StreamError::Allocation)?;
        buffer.resize(length, 0);
        Ok(Self {
            position: length,
            buffer,
            salt_state: ((instance as u32 as u64) << 32) | (salt as u32 as u64),
            instance,
            salt,
            entropy,
        })
    }
    #[inline]
    fn mix_state(state: &mut u64) -> u64 {
        *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = *state;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }
    pub fn salt_bytes(&mut self, bytes: &mut [u8]) {
        Self::salt_bytes_with(&mut self.salt_state, bytes);
    }
    fn salt_bytes_with(salt_state: &mut u64, bytes: &mut [u8]) {
        let (chunks, tail) = bytes.as_chunks_mut::<8>();
        let mut state = *salt_state;
        for chunk in chunks {
            let mask = Self::mix_state(&mut state);
            let word = u64::from_le_bytes(*chunk) ^ mask;
            *chunk = word.to_le_bytes();
        }
        if !tail.is_empty() {
            let mask = Self::mix_state(&mut state).to_le_bytes();
            for (index, byte) in tail.iter_mut().enumerate() {
                *byte ^= mask[index];
            }
        }
        *salt_state = state;
    }
    #[inline]
    pub fn next_i32(&mut self) -> Result<i32> {
        if self.position >= self.buffer.len() {
            self.refill()?;
        }
        let pos = self.position;
        let bytes: &[u8; 4] = self.buffer[pos..pos + 4]
            .try_into()
            .expect("aligned 4-byte stream buffer");
        let value = (u32::from_le_bytes(*bytes) & 0x7fff_ffff) as i32;
        self.position = pos + 4;
        Ok(if value == i32::MAX { value - 1 } else { value })
    }
    #[cold]
    fn refill(&mut self) -> Result<()> {
        self.entropy.fill(&mut self.buffer)?;
        Self::salt_bytes_with(&mut self.salt_state, &mut self.buffer);
        self.position = 0;
        Ok(())
    }
    pub fn next_double(&mut self) -> Result<f64> {
        Ok(self.next_i32()? as f64 * (1.0 / i32::MAX as f64))
    }
    pub fn below(&mut self, max: i32) -> Result<i32> {
        if max < 0 {
            return Err(StreamError::InvalidRange);
        }
        Ok(mono_i32(self.next_double()? * max as f64))
    }
    pub fn between(&mut self, min: i32, max: i32) -> Result<i32> {
        if min > max {
            return Err(StreamError::InvalidRange);
        }
        let width = max as i64 - min as i64;
        Ok(mono_i32(self.next_double()? * width as f64).wrapping_add(min))
    }
    pub fn fill_bytes(&mut self, output: &mut [u8]) -> Result<()> {
        self.entropy.fill(output)?;
        self.salt_bytes(output);
        Ok(())
    }
    pub fn snapshot(&self) -> CryptoSnapshot {
        CryptoSnapshot {
            buffer: self.buffer.clone(),
            position: self.position,
            salt_state: self.salt_state,
            instance: self.instance,
            salt: self.salt,
        }
    }
    /// Restore a checkpoint only when its constructor identity and buffer shape
    /// agree; entropy provider remains the world's original shared provider.
    pub fn restore(&mut self, snapshot: &CryptoSnapshot) -> Result<()> {
        if snapshot.salt != self.salt
            || snapshot.instance != self.instance
            || snapshot.buffer.len() != self.buffer.len()
            || snapshot.position > snapshot.buffer.len()
            || !snapshot.position.is_multiple_of(4)
        {
            return Err(StreamError::InvalidBufferSize);
        }
        self.buffer.clone_from(&snapshot.buffer);
        self.position = snapshot.position;
        self.salt_state = snapshot.salt_state;
        Ok(())
    }
}

#[derive(Clone)]
pub enum RandomStream {
    Seeded(MonoRandom),
    Crypto(BufferedCrypto),
}
impl fmt::Debug for RandomStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Seeded(_) => f.write_str("Seeded(MonoRandom)"),
            Self::Crypto(value) => value.fmt(f),
        }
    }
}
impl RandomStream {
    /// Engine checkpoint/debug state only; the script API cannot access it.
    pub fn seeded_snapshot(&self) -> Option<(usize, usize, [i32; 56])> {
        match self {
            Self::Seeded(random) => Some(random.snapshot()),
            Self::Crypto(_) => None,
        }
    }
    pub fn next_i32(&mut self) -> Result<i32> {
        match self {
            Self::Seeded(random) => Ok(random.next_i32()),
            Self::Crypto(random) => random.next_i32(),
        }
    }
    pub fn next_double(&mut self) -> Result<f64> {
        match self {
            Self::Seeded(random) => Ok(random.next_double()),
            Self::Crypto(random) => random.next_double(),
        }
    }
    pub fn below(&mut self, max: i32) -> Result<i32> {
        match self {
            Self::Seeded(random) => random.below(max).map_err(|_| StreamError::InvalidRange),
            Self::Crypto(random) => random.below(max),
        }
    }
    pub fn between(&mut self, min: i32, max: i32) -> Result<i32> {
        match self {
            Self::Seeded(random) => random
                .between(min, max)
                .map_err(|_| StreamError::InvalidRange),
            Self::Crypto(random) => random.between(min, max),
        }
    }
    pub fn fill_bytes(&mut self, output: &mut [u8]) -> Result<()> {
        match self {
            Self::Seeded(random) => {
                random.fill_bytes(output);
                Ok(())
            }
            Self::Crypto(random) => random.fill_bytes(output),
        }
    }
}

fn hash_seed(bytes: &[u8; 16]) -> i32 {
    let hash = Sha256::digest(bytes);
    i32::from_le_bytes(hash[..4].try_into().expect("SHA-256 output prefix")) & i32::MAX
}
fn derived_seed(random: &mut MonoRandom) -> i32 {
    let mut bytes = [0; 16];
    random.fill_bytes(&mut bytes);
    hash_seed(&bytes)
}
pub fn sha_seed(random: &mut RandomStream) -> Result<i32> {
    let mut bytes = [0; 16];
    random.fill_bytes(&mut bytes)?;
    Ok(hash_seed(&bytes))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamMode {
    Simulation,
    Leaderboard,
}
pub struct StreamFactory {
    pub entropy: Entropy,
    instances: i32,
    default_global: Option<MonoRandom>,
    default_thread: Option<MonoRandom>,
}
impl StreamFactory {
    pub fn new(entropy: Entropy) -> Self {
        Self {
            entropy,
            instances: 0,
            default_global: None,
            default_thread: None,
        }
    }
    pub fn instance_count(&self) -> i32 {
        self.instances
    }
    pub fn crypto(&mut self, salt: i32, buffer_bytes: i32) -> Result<BufferedCrypto> {
        let next = self.instances.wrapping_add(1);
        let stream = BufferedCrypto::new(salt, buffer_bytes, next, self.entropy.clone())?;
        self.instances = next;
        Ok(stream)
    }
    /// Reproduce the shipped System.Random() global/thread seed lifecycle.
    /// This provider is separate from surrogate crop entropy, like the host.
    pub fn default_seed(&mut self) -> Result<i32> {
        if self.default_global.is_none() {
            let mut bytes = [0; 4];
            getrandom::fill(&mut bytes).map_err(|error| StreamError::Entropy(error.to_string()))?;
            self.default_global = Some(MonoRandom::new(i32::from_le_bytes(bytes)));
        }
        if self.default_thread.is_none() {
            let seed = self.default_global.as_mut().unwrap().next_i32();
            self.default_thread = Some(MonoRandom::new(seed));
        }
        Ok(self.default_thread.as_mut().unwrap().next_i32())
    }
}

#[derive(Clone)]
pub struct WorldRandoms {
    pub mode: StreamMode,
    pub requested_seed: i32,
    pub resolved_primary_seed: i32,
    pub primary: MonoRandom,
    pub various: RandomStream,
    pub maze: RandomStream,
    pub snake: RandomStream,
    pub cactus: RandomStream,
    pub sunflower: RandomStream,
    pub pumpkin: RandomStream,
    pub poly: RandomStream,
    pub random: RandomStream,
    pub worldgen: RandomStream,
    pub bamboo: RandomStream,
}
impl fmt::Debug for WorldRandoms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorldRandoms")
            .field("mode", &self.mode)
            .field("requested_seed", &self.requested_seed)
            .field("resolved_primary_seed", &self.resolved_primary_seed)
            .finish_non_exhaustive()
    }
}
impl WorldRandoms {
    pub fn new(seed: i32, mode: StreamMode, factory: &mut StreamFactory) -> Result<Self> {
        Self::with_resolved_seed(seed, None, mode, factory)
    }
    pub fn with_resolved_seed(
        seed: i32,
        resolved: Option<i32>,
        mode: StreamMode,
        factory: &mut StreamFactory,
    ) -> Result<Self> {
        let resolved_primary_seed = if seed >= 0 {
            if resolved.is_some_and(|value| value != seed) {
                return Err(StreamError::InvalidRange);
            }
            seed
        } else if let Some(value) = resolved {
            value
        } else {
            factory.default_seed()?
        };
        let mut primary = MonoRandom::new(resolved_primary_seed);
        fn crop(
            primary: &mut MonoRandom,
            seed: i32,
            mode: StreamMode,
            factory: &mut StreamFactory,
        ) -> Result<RandomStream> {
            match mode {
                StreamMode::Simulation => {
                    Ok(RandomStream::Seeded(MonoRandom::new(derived_seed(primary))))
                }
                StreamMode::Leaderboard => Ok(RandomStream::Crypto(factory.crypto(seed, 4096)?)),
            }
        }
        let various = crop(&mut primary, seed, mode, factory)?;
        let maze = crop(&mut primary, seed, mode, factory)?;
        let snake = crop(&mut primary, seed, mode, factory)?;
        let cactus = crop(&mut primary, seed, mode, factory)?;
        let sunflower = crop(&mut primary, seed, mode, factory)?;
        let pumpkin = crop(&mut primary, seed, mode, factory)?;
        let poly = crop(&mut primary, seed, mode, factory)?;
        let random = crop(&mut primary, seed, mode, factory)?;
        let worldgen = RandomStream::Seeded(MonoRandom::new(derived_seed(&mut primary)));
        let bamboo = crop(&mut primary, seed, mode, factory)?;
        Ok(Self {
            mode,
            requested_seed: seed,
            resolved_primary_seed,
            primary,
            various,
            maze,
            snake,
            cactus,
            sunflower,
            pumpkin,
            poly,
            random,
            worldgen,
            bamboo,
        })
    }
    pub fn next_leaderboard_seed(&mut self) -> Result<i32> {
        let mut sum = 0_i32;
        for stream in [
            &mut self.various,
            &mut self.sunflower,
            &mut self.snake,
            &mut self.random,
            &mut self.pumpkin,
            &mut self.poly,
            &mut self.maze,
            &mut self.cactus,
            &mut self.worldgen,
        ] {
            sum = sum.wrapping_add(stream.next_i32()?);
        }
        Ok(sum.wrapping_abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_generator_core_matches_rfc_7539_block() {
        // RFC 7539 2.3.2: key 00..1f, block counter 1, nonce 00000009 0000004a 00000000.
        let mut key = [0_u32; 8];
        for (index, word) in key.iter_mut().enumerate() {
            let base = 4 * index as u8;
            *word = u32::from_le_bytes([base, base + 1, base + 2, base + 3]);
        }
        let mut generator = NativeGenerator {
            key,
            counter: 1 | (0x0900_0000_u64 << 32),
            nonce: [0x4a00_0000, 0],
        };
        let mut output = [0_u8; 64];
        generator.block::<20>(&mut output);
        let expected_start = [
            0x10, 0xf1, 0xe7, 0xe4, 0xd1, 0x3b, 0x59, 0x15, 0x50, 0x0f, 0xdd, 0x1f, 0xa3, 0x20,
            0x71, 0xc4,
        ];
        let expected_end = [
            0xb5, 0x12, 0x9c, 0xd1, 0xde, 0x16, 0x4e, 0xb9, 0xcb, 0xd0, 0x83, 0xe8, 0xa2, 0x50,
            0x3c, 0x4e,
        ];
        assert_eq!(output[..16], expected_start);
        assert_eq!(output[48..64], expected_end);
        assert_eq!(generator.counter, 2 | (0x0900_0000_u64 << 32));
        // A partial block still consumes its counter.
        let mut partial = [0_u8; 40];
        generator.fill(&mut partial);
        assert_eq!(generator.counter, 3 | (0x0900_0000_u64 << 32));
        let entropy = Entropy::native();
        let (mut a, mut b) = ([0_u8; 64], [0_u8; 64]);
        entropy.fill(&mut a).unwrap();
        entropy.fill(&mut b).unwrap();
        assert_ne!(a, b);
    }
    #[test]
    fn failed_replay_refill_does_not_advance_stream_or_entropy() {
        let entropy = Entropy::replay(vec![1, 2, 3, 4, 5, 6, 7]);
        let mut stream = BufferedCrypto::new(11, 8, 1, entropy.clone()).unwrap();
        let before = stream.snapshot();
        assert_eq!(stream.next_i32(), Err(StreamError::ReplayExhausted));
        let after = stream.snapshot();
        assert_eq!(after.buffer, before.buffer);
        assert_eq!(after.position, before.position);
        assert_eq!(after.salt_state, before.salt_state);
        assert_eq!(entropy.counters().unwrap(), (0, 0));
        let mut remaining = [0; 7];
        entropy.fill(&mut remaining).unwrap();
        assert_eq!(remaining, [1, 2, 3, 4, 5, 6, 7]);
    }
    #[test]
    fn failed_constructor_does_not_consume_an_instance_identity() {
        let mut factory = StreamFactory::new(Entropy::seeded(1));
        assert!(factory.crypto(0, i32::MAX).is_err());
        assert_eq!(factory.instance_count(), 0);
        assert_eq!(factory.crypto(0, 8).unwrap().snapshot().instance, 1);
    }
    #[test]
    fn restore_rejects_different_constructor_identity() {
        let entropy = Entropy::seeded(9);
        let mut first = BufferedCrypto::new(3, 8, 1, entropy.clone()).unwrap();
        let second = BufferedCrypto::new(3, 8, 2, entropy).unwrap();
        assert!(first.restore(&second.snapshot()).is_err());
        assert_eq!(first.snapshot().instance, 1);
    }
}
