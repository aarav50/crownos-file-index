//! Every passage's vector of meaning, held in memory so that a search compares against all of
//! them in a few milliseconds.

/// One passage: the file it is from, by its id in the index, and where it starts in the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Passage {
    pub file: i64,
    pub start: u32,
}

/// The best passage of a file for a search, and how near its meaning is (the cosine, -1 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Nearest {
    pub passage: Passage,
    pub score: f32,
}

/// The vectors in one flat list, `dimensions` numbers each, beside the passages they stand for.
#[derive(Debug, Default)]
pub struct VectorStore {
    dimensions: usize,
    passages: Vec<Passage>,
    values: Vec<f32>,
}

impl VectorStore {
    pub fn new(dimensions: usize) -> Self {
        Self {
            dimensions,
            ..Self::default()
        }
    }

    pub fn len(&self) -> usize {
        self.passages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.passages.is_empty()
    }

    /// Adds a passage; a vector of the wrong length is not kept.
    pub fn insert(&mut self, passage: Passage, vector: &[f32]) {
        if vector.len() == self.dimensions {
            self.passages.push(passage);
            self.values.extend_from_slice(vector);
        }
    }

    /// The files whose best passage scores at least `min_score`, best first, at most `limit`.
    pub fn nearest(&self, query: &[f32], limit: usize, min_score: f32) -> Vec<Nearest> {
        if query.len() != self.dimensions || self.dimensions == 0 {
            return Vec::new();
        }
        let mut best: std::collections::HashMap<i64, Nearest> = std::collections::HashMap::new();
        for (passage, vector) in self
            .passages
            .iter()
            .zip(self.values.chunks_exact(self.dimensions))
        {
            let score: f32 = vector.iter().zip(query).map(|(a, b)| a * b).sum();
            if score < min_score {
                continue;
            }
            let entry = best.entry(passage.file).or_insert(Nearest {
                passage: *passage,
                score,
            });
            if score > entry.score {
                *entry = Nearest {
                    passage: *passage,
                    score,
                };
            }
        }
        let mut found: Vec<Nearest> = best.into_values().collect();
        found.sort_by(|left, right| right.score.total_cmp(&left.score));
        found.truncate(limit);
        found
    }
}

/// A vector as the bytes the index keeps: little-endian `f32`s.
pub fn to_bytes(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|value| value.to_le_bytes()).collect()
}

pub fn from_bytes(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|four| f32::from_le_bytes([four[0], four[1], four[2], four[3]]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_file_counts_once_by_its_best_passage() {
        let mut store = VectorStore::new(2);
        store.insert(Passage { file: 1, start: 0 }, &[1.0, 0.0]);
        store.insert(Passage { file: 1, start: 90 }, &[0.6, 0.8]);
        store.insert(Passage { file: 2, start: 0 }, &[0.0, 1.0]);
        store.insert(Passage { file: 3, start: 0 }, &[1.0]);
        let found = store.nearest(&[0.0, 1.0], 5, 0.5);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].passage, Passage { file: 2, start: 0 });
        assert_eq!(found[1].passage, Passage { file: 1, start: 90 });
        assert_eq!(store.len(), 3, "a vector of the wrong length is not kept");
    }

    #[test]
    fn vectors_survive_the_bytes() {
        let vector = [0.25, -1.5, 3.0];
        assert_eq!(from_bytes(&to_bytes(&vector)), vector);
    }
}
