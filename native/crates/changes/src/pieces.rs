//! Cutting a stream of bytes into pieces: lines of a diff, records of a status.
//!
//! What git prints arrives in chunks that end anywhere, and nobody knows how long a piece will
//! be: a generated file can be one line of fifty megabytes. So a piece is collected only up to
//! a limit. What comes after that is thrown away as it arrives, and the piece is handed over
//! with a mark that says it was cut.

pub(crate) struct Pieces {
    /// The byte that ends a piece.
    end: u8,
    /// How many bytes of one piece are kept.
    limit: usize,
    /// The piece that has not ended yet, as far as it is kept.
    piece: Vec<u8>,
    /// More of that piece came than is kept.
    cut: bool,
}

impl Pieces {
    pub fn new(end: u8, limit: usize) -> Self {
        Self { end, limit, piece: Vec::new(), cut: false }
    }

    /// Takes more bytes. Every piece that is complete now is handed to `take`, together with
    /// whether it was cut.
    pub fn push(&mut self, bytes: &[u8], take: &mut dyn FnMut(&[u8], bool)) {
        let mut rest = bytes;
        while let Some(at) = rest.iter().position(|byte| *byte == self.end) {
            self.collect(&rest[..at]);
            take(&self.piece, self.cut);
            self.piece.clear();
            self.cut = false;
            rest = &rest[at + 1..];
        }
        self.collect(rest);
    }

    /// The stream is over. What came after the last end is a piece too, unless it is empty.
    pub fn finish(&mut self, take: &mut dyn FnMut(&[u8], bool)) {
        if !self.piece.is_empty() || self.cut {
            take(&self.piece, self.cut);
            self.piece.clear();
            self.cut = false;
        }
    }

    fn collect(&mut self, bytes: &[u8]) {
        let room = self.limit - self.piece.len();
        self.piece.extend_from_slice(&bytes[..bytes.len().min(room)]);
        self.cut |= bytes.len() > room;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything `Pieces` hands over when `text` is fed to it in chunks of `chunk` bytes.
    fn cut_up(text: &[u8], chunk: usize, limit: usize) -> Vec<(String, bool)> {
        let mut pieces = Pieces::new(b'\n', limit);
        let mut found = Vec::new();
        let mut take = |piece: &[u8], cut: bool| found.push((String::from_utf8_lossy(piece).into_owned(), cut));
        for part in text.chunks(chunk) {
            pieces.push(part, &mut take);
        }
        pieces.finish(&mut take);
        found
    }

    #[test]
    fn pieces_come_out_the_same_however_the_bytes_arrive() {
        let text = b"one\n\ntwo two\nlast without an end";
        let whole = cut_up(text, text.len(), 100);
        assert_eq!(whole, [("one".to_string(), false), (String::new(), false), ("two two".to_string(), false), ("last without an end".to_string(), false)]);
        for chunk in 1..text.len() {
            assert_eq!(cut_up(text, chunk, 100), whole, "in chunks of {chunk}");
        }
    }

    #[test]
    fn a_piece_longer_than_the_limit_is_cut_and_says_so() {
        let found = cut_up(b"short\nmuch too long for this\nok", 4, 8);
        assert_eq!(found, [("short".to_string(), false), ("much too".to_string(), true), ("ok".to_string(), false)]);
    }

    #[test]
    fn text_that_ends_with_its_end_mark_has_no_empty_piece_after_it() {
        assert_eq!(cut_up(b"a\nb\n", 3, 100), [("a".to_string(), false), ("b".to_string(), false)]);
        assert!(cut_up(b"", 1, 100).is_empty());
    }
}
