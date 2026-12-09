//! Per-tab activity tracking, used to identify inactive tabs.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityState {
    /// The tab in front.
    Active,
    /// Hidden, but busy doing something the user cares about (animating,
    /// playing media) or touched recently.
    BackgroundBusy,
    /// Hidden and idle for less than the inactivity threshold.
    Background,
    /// Hidden and idle for longer than the threshold. Eligible for policies.
    Inactive,
    /// The WebView was dropped to free resources; only metadata remains.
    Discarded,
}

#[derive(Clone, Debug)]
pub struct TabActivity {
    last_interaction: Instant,
    visible: bool,
    animating: bool,
    playing_media: bool,
    discarded: bool,
}

impl TabActivity {
    pub fn new(now: Instant) -> Self {
        Self {
            last_interaction: now,
            visible: false,
            animating: false,
            playing_media: false,
            discarded: false,
        }
    }

    /// The user interacted with the tab (input, navigation).
    pub fn touch(&mut self, now: Instant) {
        self.last_interaction = now;
    }

    pub fn set_visible(&mut self, visible: bool, now: Instant) {
        if self.visible != visible {
            // Hiding or showing a tab counts as interaction, so the idle timer
            // only starts once the tab goes to the background.
            self.last_interaction = now;
        }
        self.visible = visible;
        if visible {
            self.discarded = false;
        }
    }

    pub fn set_animating(&mut self, animating: bool) {
        self.animating = animating;
    }

    pub fn set_playing_media(&mut self, playing: bool) {
        self.playing_media = playing;
    }

    pub fn set_discarded(&mut self, discarded: bool) {
        self.discarded = discarded;
        if discarded {
            self.animating = false;
            self.playing_media = false;
        }
    }

    pub fn idle_for(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.last_interaction)
    }

    pub fn state(&self, now: Instant, inactive_after: Duration) -> ActivityState {
        if self.discarded {
            ActivityState::Discarded
        } else if self.visible {
            ActivityState::Active
        } else if self.playing_media || self.animating {
            ActivityState::BackgroundBusy
        } else if self.idle_for(now) >= inactive_after {
            ActivityState::Inactive
        } else {
            ActivityState::Background
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn lifecycle() {
        let t0 = Instant::now();
        let mut tab = TabActivity::new(t0);
        tab.set_visible(true, t0);
        assert_eq!(tab.state(t0 + 60 * MIN, MIN), ActivityState::Active);

        let hidden_at = t0 + 10 * MIN;
        tab.set_visible(false, hidden_at);
        assert_eq!(tab.state(hidden_at + Duration::from_secs(30), MIN), ActivityState::Background);
        assert_eq!(tab.state(hidden_at + MIN, MIN), ActivityState::Inactive);

        tab.touch(hidden_at + MIN);
        assert_eq!(tab.state(hidden_at + MIN, MIN), ActivityState::Background);
    }

    #[test]
    fn media_and_animation_keep_tab_busy() {
        let t0 = Instant::now();
        let mut tab = TabActivity::new(t0);
        tab.set_playing_media(true);
        assert_eq!(tab.state(t0 + 10 * MIN, MIN), ActivityState::BackgroundBusy);
        tab.set_playing_media(false);
        tab.set_animating(true);
        assert_eq!(tab.state(t0 + 10 * MIN, MIN), ActivityState::BackgroundBusy);
    }

    #[test]
    fn discard_and_restore() {
        let t0 = Instant::now();
        let mut tab = TabActivity::new(t0);
        tab.set_playing_media(true);
        tab.set_discarded(true);
        assert_eq!(tab.state(t0, MIN), ActivityState::Discarded);
        tab.set_visible(true, t0 + MIN);
        assert_eq!(tab.state(t0 + MIN, MIN), ActivityState::Active);
    }
}
