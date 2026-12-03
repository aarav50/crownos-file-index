//! Cuts a file's text into passages of a few lines, the unit a vector of meaning stands for.

/// A passage ends at the first line break after this many characters.
const TARGET_CHARS: usize = 1000;
/// A passage shorter than this, after trimming, says too little to stand for anything.
const MIN_CHARS: usize = 40;
/// The passages kept from one file; a long file is known by its start.
const MAX_CHUNKS: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chunk<'text> {
    /// Where the passage starts in the text, in bytes.
    pub start: usize,
    pub text: &'text str,
}

/// The passages of `text`, made of whole lines.
pub fn chunks(text: &str) -> Vec<Chunk<'_>> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        at += line.len();
        if at - start >= TARGET_CHARS {
            push(&mut found, text, start, at);
            start = at;
            if found.len() == MAX_CHUNKS {
                return found;
            }
        }
    }
    push(&mut found, text, start, text.len());
    found
}

fn push<'text>(found: &mut Vec<Chunk<'text>>, text: &'text str, start: usize, end: usize) {
    let piece = &text[start..end];
    if piece.trim().len() >= MIN_CHARS {
        found.push(Chunk { start, text: piece });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passages_are_whole_lines_of_about_a_thousand_characters() {
        let line = "a line of text that is long enough to count for something\n";
        let text = line.repeat(60);
        let found = chunks(&text);
        assert!(found.len() >= 3);
        assert!(found.iter().all(|chunk| chunk.text.ends_with('\n')));
        assert_eq!(found[1].start, found[0].text.len());
        assert!(chunks("tiny").is_empty());
    }
}
