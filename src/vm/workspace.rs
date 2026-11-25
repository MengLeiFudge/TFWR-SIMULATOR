//! Mono workspace dictionary enumeration, including its capacity/lock growth.
//!
//! File insertion order and the runtime's processor count are environment inputs.
//! Callers must preserve those inputs when matching an existing game workspace.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Profile {
    pub processors: usize,
    pub capacity: usize,
    pub grow_locks: bool,
}

impl Profile {
    pub fn mono_default(processors: usize) -> Self {
        Self {
            processors,
            capacity: 31,
            grow_locks: true,
        }
    }
}

#[derive(Clone, Debug)]
struct Entry {
    key: String,
    hash: usize,
}

#[derive(Clone, Debug)]
pub struct WorkspaceOrder {
    buckets: Vec<Vec<Entry>>,
    counts: Vec<usize>,
    budget: i32,
    grow_locks: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidProfile,
    CapacityOverflow,
}

impl WorkspaceOrder {
    pub fn new(profile: Profile) -> Result<Self, Error> {
        if profile.processors == 0
            || profile.processors > i32::MAX as usize
            || profile.capacity > i32::MAX as usize
        {
            return Err(Error::InvalidProfile);
        }
        let capacity = profile.capacity.max(profile.processors);
        Ok(Self {
            buckets: vec![Vec::new(); capacity],
            counts: vec![0; profile.processors],
            budget: (capacity / profile.processors) as i32,
            grow_locks: profile.grow_locks,
        })
    }

    fn hash(key: &str) -> usize {
        (crate::value::string_hash(&key.encode_utf16().collect::<Vec<_>>()) & i32::MAX) as usize
    }

    /// Returns whether this operation inserted a new name. Replacements retain order.
    pub fn set(&mut self, key: String) -> Result<bool, Error> {
        let hash = Self::hash(&key);
        let bucket = hash % self.buckets.len();
        if self.buckets[bucket].iter().any(|entry| entry.key == key) {
            return Ok(false);
        }
        self.buckets[bucket].insert(0, Entry { key, hash });
        let lock = bucket % self.counts.len();
        self.counts[lock] += 1;
        if self.counts[lock] > self.budget as usize {
            self.grow()?;
        }
        Ok(true)
    }

    pub fn remove(&mut self, key: &str) -> bool {
        let bucket = Self::hash(key) % self.buckets.len();
        let Some(index) = self.buckets[bucket]
            .iter()
            .position(|entry| entry.key == key)
        else {
            return false;
        };
        self.buckets[bucket].remove(index);
        let lock = bucket % self.counts.len();
        self.counts[lock] -= 1;
        true
    }

    pub fn clear(&mut self) {
        self.buckets = vec![Vec::new(); 31];
        self.counts.fill(0);
        self.budget = (31 / self.counts.len()).max(1) as i32;
    }

    fn grow(&mut self) -> Result<(), Error> {
        if self.counts.iter().sum::<usize>() < self.buckets.len() / 4 {
            self.budget = self.budget.wrapping_mul(2);
            if self.budget < 0 {
                self.budget = i32::MAX;
            }
            return Ok(());
        }
        let mut capacity = self
            .buckets
            .len()
            .checked_mul(2)
            .and_then(|n| n.checked_add(1))
            .ok_or(Error::CapacityOverflow)?;
        while capacity.is_multiple_of(3) || capacity.is_multiple_of(5) || capacity.is_multiple_of(7)
        {
            capacity = capacity.checked_add(2).ok_or(Error::CapacityOverflow)?;
        }
        // This is Mono's maximum bucket count. Allocating it is still subject to
        // the host allocator; the algorithm never silently substitutes an order.
        capacity = capacity.min(2_146_435_071);
        let locks = if self.grow_locks && self.counts.len() < 1024 {
            self.counts.len() * 2
        } else {
            self.counts.len()
        };
        let mut buckets = vec![Vec::new(); capacity];
        let mut counts = vec![0; locks];
        for old in self.buckets.drain(..) {
            for entry in old {
                let bucket = entry.hash % capacity;
                counts[bucket % locks] += 1;
                buckets[bucket].insert(0, entry);
            }
        }
        self.buckets = buckets;
        self.counts = counts;
        self.budget = (capacity / locks).max(1) as i32;
        Ok(())
    }

    pub fn ordered_keys(&self) -> Vec<String> {
        self.buckets
            .iter()
            .flatten()
            .map(|entry| entry.key.clone())
            .collect()
    }
    pub fn bucket_count(&self) -> usize {
        self.buckets.len()
    }
    pub fn lock_count(&self) -> usize {
        self.counts.len()
    }
    pub fn budget(&self) -> i32 {
        self.budget
    }
    pub fn lock_counts(&self) -> &[usize] {
        &self.counts
    }
}

pub fn ordered_keys(
    keys: impl IntoIterator<Item = String>,
    profile: Profile,
) -> Result<Vec<String>, Error> {
    let mut workspace = WorkspaceOrder::new(profile)?;
    for key in keys {
        workspace.set(key)?;
    }
    Ok(workspace.ordered_keys())
}
