use super::{InitTracker, InitTrackerDrain, MemoryInitKind};
use crate::resource::Buffer;
use alloc::sync::Arc;
use core::ops::Range;

#[derive(Debug, Clone)]
pub(crate) struct BufferInitTrackerAction {
    pub buffer: Arc<Buffer>,
    pub range: Range<wgt::BufferAddress>,
    pub kind: MemoryInitKind,
}

pub(crate) type BufferInitTracker = InitTracker<wgt::BufferAddress>;

impl BufferInitTracker {
    /// Checks if an action has/requires any effect on the initialization status
    /// and shrinks its range if possible.
    pub(crate) fn check_action(
        &self,
        action: &BufferInitTrackerAction,
    ) -> Option<BufferInitTrackerAction> {
        self.create_action(&action.buffer, action.range.clone(), action.kind)
    }

    /// Creates an action if it would have any effect on the initialization
    /// status and shrinks the range if possible.
    pub(crate) fn create_action(
        &self,
        buffer: &Arc<Buffer>,
        query_range: Range<wgt::BufferAddress>,
        kind: MemoryInitKind,
    ) -> Option<BufferInitTrackerAction> {
        self.check(query_range)
            .map(|range| BufferInitTrackerAction {
                buffer: buffer.clone(),
                range,
                kind,
            })
    }

    /// Drains the uninitialized ranges of the words a use of `range` touches.
    ///
    /// What is drained is zeroed by `clear_buffer`, which clears whole words
    /// of [`wgt::COPY_BUFFER_ALIGNMENT`] bytes only, but a use need not lie on
    /// words: an index buffer of 16-bit indices is bound at any even offset
    /// and for any even size, and a uniform binding may have any size. So
    /// `range` is widened at both ends to the words it touches. Since every
    /// other drain (a copy, a write, a mapping) is already whole words, the
    /// tracker's ranges stay on words, a word is either initialized or not
    /// as a whole, and every range drained here starts and ends on a word.
    pub(crate) fn drain_words(
        &mut self,
        range: Range<wgt::BufferAddress>,
    ) -> InitTrackerDrain<'_, wgt::BufferAddress> {
        let start = range.start - range.start % wgt::COPY_BUFFER_ALIGNMENT;
        let end_remainder = range.end % wgt::COPY_BUFFER_ALIGNMENT;
        let end = if end_remainder == 0 {
            range.end
        } else {
            range.end + wgt::COPY_BUFFER_ALIGNMENT - end_remainder
        };
        self.drain(start..end)
    }
}

#[cfg(test)]
mod test {
    use alloc::vec::Vec;
    use core::ops::Range;

    use super::BufferInitTracker;

    fn drained(tracker: &mut BufferInitTracker, range: Range<u64>) -> Vec<Range<u64>> {
        tracker.drain_words(range).collect()
    }

    #[test]
    fn a_use_off_a_word_drains_the_words_it_touches() {
        // A 16-bit index buffer bound at byte 2 for three indices, over bytes
        // nothing wrote: the first word is cleared whole, not from byte 2.
        let mut tracker = BufferInitTracker::new(16);
        assert_eq!(drained(&mut tracker, 2..8), [0..8]);
        // Nothing of the first word is left to clear from its own start.
        assert_eq!(drained(&mut tracker, 0..2), []);
        // A use ending off a word clears through the end of that word.
        assert_eq!(drained(&mut tracker, 10..14), [8..16]);
        assert_eq!(tracker.check(0..16), None);
    }

    #[test]
    fn every_range_drained_for_uses_off_words_is_whole_words() {
        // Uses at every even offset and size, in a seeded order, over buffers
        // of several whole-word sizes: whatever was drained before, every
        // range a use drains starts and ends on a word, and the words drained
        // are exactly the words the use touches that no use touched before.
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..2000 {
            let size = 4 * (1 + next() % 16);
            let mut tracker = BufferInitTracker::new(size);
            let mut touched = [false; 16];
            for _ in 0..8 {
                let start = 2 * (next() % (size / 2));
                let end = (start + 2 * (1 + next() % ((size - start) / 2))).min(size);
                let expected: Vec<u64> = (start / 4..end.div_ceil(4))
                    .filter(|word| !touched[*word as usize])
                    .collect();
                let mut words = Vec::new();
                for range in tracker.drain_words(start..end) {
                    assert_eq!(range.start % 4, 0, "{range:?} drained for {start}..{end}");
                    assert_eq!(range.end % 4, 0, "{range:?} drained for {start}..{end}");
                    words.extend(range.start / 4..range.end / 4);
                }
                assert_eq!(words, expected, "words drained for {start}..{end}");
                for word in start / 4..end.div_ceil(4) {
                    touched[word as usize] = true;
                }
            }
        }
    }
}
