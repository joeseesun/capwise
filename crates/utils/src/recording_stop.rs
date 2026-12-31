use std::{future::Future, time::Duration};

/// How long one audio source may take to stop before the recording moves on.
///
/// A microphone whose teardown never returns (a device that stops delivering
/// samples, or a backend call that blocks) must not hold the whole recording:
/// past this the pipeline finalizes with the audio it already has.
pub const AUDIO_SOURCE_STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// The source was still stopping when [`AUDIO_SOURCE_STOP_TIMEOUT`] passed,
/// so the recording continued without waiting for it.
#[derive(Debug, PartialEq, Eq)]
pub struct AudioSourceAbandoned;

/// Awaits one source's stop, but only until [`AUDIO_SOURCE_STOP_TIMEOUT`].
///
/// The stop keeps running after [`AudioSourceAbandoned`]: dropping it would
/// be wrong for a teardown that is mid system call, and the caller drops the
/// source itself once it no longer needs the result.
pub async fn stop_audio_source<F, T>(stop: F) -> Result<T, AudioSourceAbandoned>
where
    F: Future<Output = T> + Send,
{
    match tokio::time::timeout(AUDIO_SOURCE_STOP_TIMEOUT, stop).await {
        Ok(value) => Ok(value),
        Err(_elapsed) => Err(AudioSourceAbandoned),
    }
}

#[cfg(test)]
mod tests {
    use super::{AUDIO_SOURCE_STOP_TIMEOUT, AudioSourceAbandoned, stop_audio_source};
    use std::time::{Duration, Instant};

    #[tokio::test]
    async fn a_source_that_never_stops_is_abandoned_at_the_deadline() {
        let started = Instant::now();

        let outcome = stop_audio_source(std::future::pending::<()>()).await;

        assert_eq!(outcome, Err(AudioSourceAbandoned));
        let elapsed = started.elapsed();
        assert!(
            elapsed >= AUDIO_SOURCE_STOP_TIMEOUT,
            "abandoned after {elapsed:?}, before the stop deadline"
        );
        assert!(
            elapsed < AUDIO_SOURCE_STOP_TIMEOUT + Duration::from_secs(2),
            "a stuck source held the stop for {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn a_source_that_stops_is_finished() {
        let outcome = stop_audio_source(std::future::ready(())).await;

        assert_eq!(outcome, Ok(()));
    }
}
