//! Version-bound run setup, completion checks and native leaderboard arithmetic.
//! The host owns program execution and joins every worker before calling finish.
use crate::{
    assets::{Catalogue, DlcType, LeaderboardType, SourceBinding},
    farm::{Error, Math, Result, Unlocks},
    numeric::{Duration, mono_i32, mono_i64},
    stock::Stock,
    streams::{StreamFactory, StreamMode, WorldRandoms},
    surface::{Config, World},
};
use std::sync::Arc;

pub const MINIMUM_SERIES_TIME: Duration = Duration(7_200_000_000_000);
pub const RESET_UNLOCKS: &[&str] = &[
    "loops",
    "for",
    "range",
    "if",
    "else",
    "elif",
    "debug",
    "debug_2",
    "timing",
    "lists",
    "dictionaries",
    "costs",
    "auto_unlock",
    "operators",
    "variables",
    "Items",
    "clear",
    "senses",
    "utilities",
    "can_harvest",
    "Entities",
    "get_world_size",
    "till",
    "use_item",
    "trade",
    "move",
    "multi_trade",
    "get_active_power",
    "North",
    "East",
    "South",
    "West",
    "functions",
    "import",
    "simulation",
    "get_water",
    "measure",
    "max_drones",
    "num_drones",
    "get_drone_id",
    "spawn_drone",
    "send",
    "receive",
    "underground_senses",
];

/// Fixed, inspectable world setup. Host-specific globals and files stay in the VM.
#[derive(Clone, Debug)]
pub struct RunConfig {
    pub binding: SourceBinding,
    pub world: Config,
    pub steam_name: String,
    pub requested_seed: i32,
    pub goal: Goal,
}
#[derive(Clone, Debug)]
pub enum Goal {
    Simulation,
    Reset(String),
    Resources(Stock),
}
#[derive(Clone, Debug)]
pub enum UnlockSpec {
    Unlock(String),
    Level(String, f64),
}
#[derive(Clone, Debug)]
pub enum UnlockSelection {
    List(Vec<UnlockSpec>),
    Dictionary(Vec<(String, f64)>),
}
/// Builtin simulate() selection conversion, including the native dictionary
/// fractional-level string behavior and tuple truncation boundary.
pub fn unlock_strings(
    catalogue: &Catalogue,
    selection: &UnlockSelection,
    single_drone: bool,
) -> Result<Vec<String>> {
    let mut result = RESET_UNLOCKS
        .iter()
        .map(|v| (*v).into())
        .collect::<Vec<String>>();
    match selection {
        UnlockSelection::List(entries) => {
            for entry in entries {
                match entry {
                    UnlockSpec::Unlock(name) => {
                        let definition = catalogue
                            .unlocks
                            .get(name)
                            .ok_or_else(|| Error("error_invalid_sim_unlocks".into()))?;
                        if !single_drone || name != "megafarm" {
                            result.push(name.clone());
                        }
                        if definition.max_level > 1 {
                            if single_drone && name == "expand" {
                                result.push(format!("{name}_5"));
                            } else if !single_drone || name != "megafarm" {
                                result.push(format!("{name}_{}", definition.max_level));
                            }
                        }
                    }
                    UnlockSpec::Level(name, level) => {
                        let definition = catalogue
                            .unlocks
                            .get(name)
                            .ok_or_else(|| Error("error_invalid_sim_unlocks".into()))?;
                        if !(*level >= 1.0 && *level <= definition.max_level as f64) {
                            return Err(Error("error_invalid_sim_unlocks".into()));
                        }
                        result.push(name.clone());
                        result.push(format!("{name}_{}", mono_i32(*level)));
                    }
                }
            }
        }
        UnlockSelection::Dictionary(entries) => {
            for (name, level) in entries {
                let definition = catalogue
                    .unlocks
                    .get(name)
                    .ok_or_else(|| Error("error_invalid_sim_unlocks".into()))?;
                let level = if *level < 0.0 || *level > definition.max_level as f64 {
                    definition.max_level as f64
                } else if *level < 1.0 {
                    continue;
                } else {
                    *level
                };
                result.push(name.clone());
                if definition.max_level > 1 {
                    result.push(format!("{name}_{}", crate::format::general(level)));
                }
            }
        }
    }
    Ok(result)
}
impl Goal {
    /// Native goals are checked after the complete Execution has ended. Achieving
    /// a resource target does not terminate any running program or spawned drone.
    pub fn met(&self, world: &World) -> bool {
        self.met_values(&world.unlocks, &world.catalogue, &world.stock)
    }
    pub fn met_values(&self, unlocks: &Unlocks, catalogue: &Catalogue, stock: &Stock) -> bool {
        match self {
            Self::Simulation => true,
            Self::Reset(name) => unlocks.is_unlocked(name, catalogue),
            Self::Resources(goal) => stock.contains(Some(goal)),
        }
    }
}
pub fn all_unlock_strings(catalogue: &Catalogue, single_drone: bool) -> Vec<String> {
    unlock_strings(
        catalogue,
        &UnlockSelection::List(
            catalogue
                .unlock_order
                .iter()
                .cloned()
                .map(UnlockSpec::Unlock)
                .collect(),
        ),
        single_drone,
    )
    .expect("catalogue unlock order contains valid definitions")
}
impl RunConfig {
    pub fn leaderboard(
        catalogue: &Catalogue,
        name: &str,
        installed_dlcs: u32,
        achievement_hats: &[String],
    ) -> Result<Self> {
        let board = catalogue
            .boards
            .get(name)
            .ok_or_else(|| Error(format!("unknown_leaderboard:{name}")))?;
        let mut unlocks = if board.everything_unlocked {
            all_unlock_strings(catalogue, board.single_drone)
        } else {
            RESET_UNLOCKS.iter().map(|v| (*v).into()).collect()
        };
        unlocks.extend(
            achievement_hats
                .iter()
                .filter(|name| {
                    board.board_type == LeaderboardType::Simulation
                        || name.as_str() != "explosive_drill"
                })
                .cloned(),
        );
        let dlcs = if (board.board_type == LeaderboardType::Simulation && board.name.is_empty())
            || board.dlc != DlcType::None
        {
            installed_dlcs
        } else {
            0
        };
        let goal = match board.board_type {
            LeaderboardType::Reset => Goal::Reset(
                if board.name == "fastest_reset" {
                    "leaderboard"
                } else {
                    "underground_leaderboard"
                }
                .into(),
            ),
            LeaderboardType::FarmResources => Goal::Resources(Stock {
                items: board.goal_items.amounts.clone(),
            }),
            LeaderboardType::Simulation => Goal::Simulation,
            LeaderboardType::None => return Err(Error("not_a_leaderboard".into())),
        };
        Ok(Self {
            binding: catalogue.binding.clone(),
            world: Config {
                unlocks,
                items: board.start_items.amounts.clone(),
                installed_dlcs: dlcs,
                single_drone: board.single_drone,
                leaderboard_type: board.board_type,
                leaderboard_name: board.name.clone(),
                fully_generate_underground: board.fully_generate_underground,
                ground_feature_whitelist: board.whitelist.clone(),
                pretended_feature_chunks: board.pretended_chunks.clone(),
                pretended_chunk_depths: board.pretended_depths.clone(),
                planting_disabled: board.board_type == LeaderboardType::FarmResources
                    && board.fully_generate_underground
                    && !matches!(board.name.as_str(), "rice" | "rice_single"),
                ..Default::default()
            },
            steam_name: board.steam_name.clone(),
            requested_seed: -1,
            goal,
        })
    }
    pub fn simulation(
        catalogue: &Catalogue,
        unlocks: Vec<String>,
        items: Stock,
        installed_dlcs: u32,
        seed: i32,
        achievement_hats: &[String],
    ) -> Result<Self> {
        if items.items.len() != catalogue.items.len() {
            return Err(Error("initial_item_count_mismatch".into()));
        }
        let mut unlocks = unlocks;
        unlocks.extend_from_slice(achievement_hats);
        Ok(Self {
            binding: catalogue.binding.clone(),
            world: Config {
                unlocks,
                items: items.items,
                installed_dlcs,
                leaderboard_type: LeaderboardType::Simulation,
                ..Default::default()
            },
            steam_name: String::new(),
            requested_seed: seed,
            goal: Goal::Simulation,
        })
    }
    pub fn stream_mode(&self) -> StreamMode {
        match self.world.leaderboard_type {
            LeaderboardType::Reset | LeaderboardType::FarmResources => StreamMode::Leaderboard,
            _ => StreamMode::Simulation,
        }
    }
    pub fn create_world(
        &self,
        catalogue: Arc<Catalogue>,
        math: Arc<dyn Math>,
        factory: &mut StreamFactory,
        resolved_primary_seed: Option<i32>,
    ) -> Result<World> {
        self.create_world_for_seed(
            self.requested_seed,
            catalogue,
            math,
            factory,
            resolved_primary_seed,
        )
    }

    pub(crate) fn create_world_for_seed(
        &self,
        seed: i32,
        catalogue: Arc<Catalogue>,
        math: Arc<dyn Math>,
        factory: &mut StreamFactory,
        resolved_primary_seed: Option<i32>,
    ) -> Result<World> {
        if catalogue.binding.asset_sha256 != self.binding.asset_sha256
            || catalogue.binding.game_hashes != self.binding.game_hashes
            || catalogue.binding.unity_version != self.binding.unity_version
        {
            return Err(Error("run_catalogue_binding_mismatch".into()));
        }
        let random = WorldRandoms::with_resolved_seed(
            seed,
            resolved_primary_seed,
            self.stream_mode(),
            factory,
        )
        .map_err(|error| Error(error.to_string()))?;
        World::new(catalogue, random, math, self.world.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Score {
    pub raw_total: Duration,
    pub runs: i32,
    pub average_ticks: i64,
    pub milliseconds: f64,
    pub exceeds_score_limit: bool,
    pub score: i32,
    pub success: bool,
}
/// The game first truncates total nanoseconds to 100ns TimeSpan ticks, then uses
/// TimeSpan division (nearest-even ticks) and truncates TotalMilliseconds to int.
pub fn score(total: Duration, runs: i32, success: bool) -> Result<Score> {
    if runs == 0 {
        return Err(Error("TimeSpan_division_by_zero".into()));
    }
    let average_ticks = mono_i64((total.timespan_ticks() as f64 / runs as f64).round_ties_even());
    let milliseconds = average_ticks as f64 * 0.0001;
    let exceeds_score_limit = milliseconds > i32::MAX as f64;
    let score = if success && !exceeds_score_limit {
        mono_i32(milliseconds)
    } else {
        0
    };
    Ok(Score {
        raw_total: total,
        runs,
        average_ticks,
        milliseconds,
        exceeds_score_limit,
        score,
        success,
    })
}
#[derive(Clone, Debug, Default)]
pub struct Series {
    pub total: Duration,
    pub runs: i32,
    pub cancelled: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Finish {
    Waiting,
    Simulation { duration: Duration },
    Repeat { seed: i32 },
    Complete(Score),
}
impl Series {
    pub fn finish(
        &mut self,
        config: &RunConfig,
        world: &mut World,
        execution_finished: bool,
    ) -> Result<Finish> {
        if !execution_finished {
            return Ok(Finish::Waiting);
        }
        if config.world.leaderboard_type == LeaderboardType::Simulation {
            return Ok(Finish::Simulation {
                duration: world.clock.now,
            });
        }
        if config.world.leaderboard_type == LeaderboardType::None {
            return Err(Error("not_a_leaderboard".into()));
        }
        self.total = self.total + world.clock.now;
        self.runs = self.runs.wrapping_add(1);
        let success = config.goal.met(world) && !self.cancelled;
        self.cancelled = false;
        if self.total >= MINIMUM_SERIES_TIME || !success {
            let result = score(self.total, self.runs, success)?;
            self.total = Duration(0);
            self.runs = 0;
            return Ok(Finish::Complete(result));
        }
        Ok(Finish::Repeat {
            seed: world
                .random
                .next_leaderboard_seed()
                .map_err(|error| Error(error.to_string()))?,
        })
    }
}
