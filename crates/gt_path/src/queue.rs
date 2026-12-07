//! A queue by distance for a search whose steps cost little: a bucket for each distance
//! (Dial's algorithm), the buckets used round and round. Pushing and popping take no sorting.

pub(crate) struct DialQueue<T> {
    /// The items at distance `d` are in bucket `d % buckets.len()`.
    buckets: Vec<Vec<T>>,
    /// No item in the queue is nearer than this.
    distance: u32,
    len: usize,
}

impl<T> DialQueue<T> {
    /// An empty queue for steps of at most `max_step`.
    pub(crate) fn new(max_step: u32) -> Self {
        DialQueue {
            buckets: (0..=max_step).map(|_| Vec::new()).collect(),
            distance: 0,
            len: 0,
        }
    }

    /// `distance` is no less than that of the last item popped (0 at first), and no more than
    /// `max_step` above it.
    pub(crate) fn push(&mut self, distance: u32, item: T) {
        debug_assert!(
            distance
                .checked_sub(self.distance)
                .is_some_and(|step| (step as usize) < self.buckets.len()),
            "{distance} is out of reach of {}",
            self.distance
        );
        let bucket = distance as usize % self.buckets.len();
        self.buckets[bucket].push(item);
        self.len += 1;
    }

    /// The nearest item and its distance; of equally near ones, the last pushed.
    pub(crate) fn pop(&mut self) -> Option<(u32, T)> {
        if self.len == 0 {
            return None;
        }
        loop {
            let bucket = self.distance as usize % self.buckets.len();
            if let Some(item) = self.buckets[bucket].pop() {
                self.len -= 1;
                return Some((self.distance, item));
            }
            self.distance += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_come_out_nearest_first_as_the_buckets_go_round() {
        let mut queue = DialQueue::new(10);
        queue.push(0, 0);
        let mut popped = Vec::new();
        // Each item brings the next ones, up to 10 further on, many times round the buckets.
        while let Some((distance, item)) = queue.pop() {
            assert_eq!(distance, item);
            popped.push(item);
            if item < 100 && item % 10 == 0 {
                for step in [10, 3, 7] {
                    queue.push(item + step, item + step);
                }
            }
        }
        let expected: Vec<u32> = (0..10)
            .flat_map(|ten| [0, 3, 7].map(|step| 10 * ten + step))
            .chain([100])
            .collect();
        assert_eq!(popped, expected);
        assert!(queue.pop().is_none());
    }
}
