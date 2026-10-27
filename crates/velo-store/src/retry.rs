use std::time::Duration;

/**
 * How often `Database::run` repeats a call that failed with a transient error
 * (`StoreError::is_transient`), and how long it waits in between. Other errors return at once.
 */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryPolicy {
    /** Commands: 3 attempts, 100 ms then 400 ms apart, so the UI hears back quickly. */
    Interactive,
    /**
     * Background work (the recorder): 7 attempts, waiting 1 s, doubling up to 30 s, about a
     * minute in all. The caller keeps its data and calls again after that.
     */
    Background,
}

const INTERACTIVE_DELAYS: [Duration; 2] = [Duration::from_millis(100), Duration::from_millis(400)];
const BACKGROUND_ATTEMPTS: u32 = 7;
const BACKGROUND_FIRST_DELAY: Duration = Duration::from_secs(1);
const BACKGROUND_MAX_DELAY: Duration = Duration::from_secs(30);

impl RetryPolicy {
    /**
     * How long to wait after the given failed attempt (1 for the first), or `None` when it was
     * the last one.
     */
    pub(crate) fn delay_after(self, attempt: u32) -> Option<Duration> {
        let index = usize::try_from(attempt.checked_sub(1)?).ok()?;
        match self {
            RetryPolicy::Interactive => INTERACTIVE_DELAYS.get(index).copied(),
            RetryPolicy::Background if attempt < BACKGROUND_ATTEMPTS => {
                let doubled = BACKGROUND_FIRST_DELAY.saturating_mul(1 << index.min(16));
                Some(doubled.min(BACKGROUND_MAX_DELAY))
            }
            RetryPolicy::Background => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interactive_tries_three_times() {
        assert_eq!(delays(RetryPolicy::Interactive), [100, 400].map(ms));
    }

    #[test]
    fn background_backs_off_from_one_second_up_to_thirty() {
        assert_eq!(
            delays(RetryPolicy::Background),
            [1000, 2000, 4000, 8000, 16000, 30000].map(ms)
        );
    }

    #[test]
    fn no_delay_before_the_first_attempt() {
        assert_eq!(RetryPolicy::Interactive.delay_after(0), None);
        assert_eq!(RetryPolicy::Background.delay_after(0), None);
    }

    /// The waits between attempts, until the policy gives up.
    fn delays(policy: RetryPolicy) -> Vec<Duration> {
        (1..)
            .map_while(|attempt| policy.delay_after(attempt))
            .collect()
    }

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }
}
