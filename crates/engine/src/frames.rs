//! The first frames of a run of them, cut without a way to fail.

/// The first `frames` of `run`, all of it when it is shorter.
pub(crate) fn first<T>(run: &[T], frames: usize) -> &[T] {
    let frames = frames.min(run.len());
    run.split_at_checked(frames).map_or(&[], |(first, _)| first)
}

/// The first `frames` of `run` to write into, all of it when it is shorter.
pub(crate) fn first_mut<T>(run: &mut [T], frames: usize) -> &mut [T] {
    let frames = frames.min(run.len());
    run.split_at_mut_checked(frames)
        .map_or(&mut [], |(first, _)| first)
}

#[cfg(test)]
mod tests {
    use super::{first, first_mut};

    #[test]
    fn the_first_frames_of_a_run_are_as_many_as_it_holds_at_most() {
        let mut run = [1, 2, 3];
        assert_eq!(first(&run, 2), &[1, 2]);
        assert_eq!(first(&run, 0), &[] as &[i32]);
        assert_eq!(first(&run, 5), &[1, 2, 3]);
        first_mut(&mut run, 2).fill(0);
        assert_eq!(run, [0, 0, 3]);
        assert_eq!(first_mut(&mut run, 9).len(), 3);
    }
}
