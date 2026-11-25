use super::LiveGame;
use crate::assets::LeaderboardType;
use serde_json::json;

impl LiveGame {
    #[cfg(feature = "ordinary-farm")]
    pub fn controller_waiting(&self) -> bool {
        self.host.controller_events.waiting()
    }
    /// Resolve a failed native StartLeaderboard against the exact still-parked effect.
    #[cfg(feature = "ordinary-farm")]
    pub fn decline_leaderboard(&mut self, id: i64, missing: bool) -> Result<(), String> {
        let drone = self
            .host
            .controller_events
            .pending_leaderboard_drone(id)
            .ok_or("no matching leaderboard request")?;
        let execution = self.execution.as_mut().ok_or("no leaderboard caller")?;
        if self.status != super::Status::Running || !execution.world.clock.paused {
            return Err("leaderboard caller no longer parked".into());
        }
        if missing {
            execution.error(drone, "error_file_not_found".into(), None)?;
            self.error = super::ErrorView::runtime(execution);
            self.status = super::Status::Error;
        } else {
            // A present window whose parser declined resumes the same native caller.
            execution.world.clock.paused = false;
        }
        Ok(())
    }

    #[cfg(feature = "ordinary-farm")]
    pub fn controller_event(&mut self, ack: i64) -> Result<Vec<u8>, String> {
        if ack == -1 {
            // A sizing call and its subsequent copy may both request attachment.
            if self.host.controller_events.attached() {
                return Ok(b"null".to_vec());
            }
            if self.status != super::Status::Idle
                || self.world().leaderboard_type != LeaderboardType::None
            {
                return Err("attach controller only once before ordinary execution".into());
            }
            self.host.controller_events = super::events::ControllerEvents::enabled();
            self.world
                .as_mut()
                .ok_or("missing cold world")?
                .controller_events = self.host.controller_events.clone();
            return Ok(b"null".to_vec());
        }
        if ack < 0 {
            return Err("invalid event acknowledgement".into());
        }
        self.host.controller_events.read(ack)
    }

    /// Apply the research button's purchase at the same scheduler boundary as a script effect.
    #[cfg(feature = "ordinary-farm")]
    pub fn manual_research(&mut self, key: &str) -> Result<bool, String> {
        if self.unavailable_view.is_some() || self.world().leaderboard_type != LeaderboardType::None
        {
            return Err("manual research requires an available ordinary parent".into());
        }
        if self.child.is_some() {
            return Ok(false);
        }
        let world = match self.execution.as_mut() {
            Some(execution) => &mut execution.world,
            None => self.world.as_mut().ok_or("ordinary world unavailable")?,
        };
        world
            .purchase_unlock(key, true)
            .map_err(|error| error.to_string())
    }

    /// Capture the ordinary parent's v3 gameplay fields at a scheduler boundary.
    /// An active child may own the display, but native saves select the stored parent.
    pub fn ordinary_progress(&self) -> Result<Vec<u8>, String> {
        if self.unavailable_view.is_some() || self.world().leaderboard_type != LeaderboardType::None
        {
            return Err("progress capture requires an available ordinary parent".into());
        }
        let world = self.world();
        let items: Vec<_> = world
            .catalogue
            .items
            .iter()
            .map(|item| {
                (
                    &item.name,
                    format!("{:016x}", world.stock.items[item.id].to_bits()),
                )
            })
            .collect();
        let unlocks: Vec<_> = world.unlocks.entries().collect();
        serde_json::to_vec(&json!({"items":items, "unlocks":unlocks})).map_err(|e| e.to_string())
    }
}
