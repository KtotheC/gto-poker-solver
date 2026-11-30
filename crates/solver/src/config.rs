use serde::Deserialize;

/// Bet-size menu for one player on one street. Sizes are **percent of pot**.
///
/// - `bet`: opening bet sizes, e.g. `[33, 75]`
/// - `raise`: raise sizes as percent of the pot after calling, e.g. `[75]`
/// - `allin`: also offer an all-in whenever betting or raising is allowed
#[derive(Debug, Clone, Default, Deserialize)]
pub struct StreetSizes {
    #[serde(default)]
    pub bet: Vec<f32>,
    #[serde(default)]
    pub raise: Vec<f32>,
    #[serde(default)]
    pub allin: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StreetConfig {
    #[serde(default)]
    pub oop: StreetSizes,
    #[serde(default)]
    pub ip: StreetSizes,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SolverConfig {
    /// 3, 4 or 5 cards, e.g. `"Ks 7d 2c"`. Sets which street the solve starts on.
    pub board: String,
    pub oop_range: String,
    pub ip_range: String,
    /// Pot at the start of the solved street (in bb or any chip unit).
    pub starting_pot: f32,
    /// Effective stack behind at the start of the solved street.
    pub effective_stack: f32,
    #[serde(default)]
    pub flop: StreetConfig,
    #[serde(default)]
    pub turn: StreetConfig,
    #[serde(default)]
    pub river: StreetConfig,
    /// Maximum raises per street (bets do not count).
    #[serde(default = "default_max_raises")]
    pub max_raises: u8,
    /// A bet/raise using at least this fraction of the remaining stack becomes all-in.
    #[serde(default = "default_allin_threshold")]
    pub allin_threshold: f32,
    #[serde(default = "default_iterations")]
    pub iterations: u32,
    /// Stop early once exploitability falls below this percent of the starting pot.
    #[serde(default = "default_target")]
    pub target_exploitability_pct: f32,
    /// How often (in iterations) to measure exploitability.
    #[serde(default = "default_check_every")]
    pub check_every: u32,
    /// Refuse to allocate trees bigger than this.
    #[serde(default = "default_max_memory_gb")]
    pub max_memory_gb: f32,
    /// Worker threads; defaults to all logical cores.
    #[serde(default)]
    pub threads: Option<usize>,
}

fn default_max_raises() -> u8 {
    3
}
fn default_allin_threshold() -> f32 {
    0.67
}
fn default_iterations() -> u32 {
    1000
}
fn default_target() -> f32 {
    0.5
}
fn default_check_every() -> u32 {
    25
}
fn default_max_memory_gb() -> f32 {
    20.0
}

impl SolverConfig {
    pub fn from_toml(s: &str) -> Result<SolverConfig, String> {
        toml::from_str(s).map_err(|e| e.to_string())
    }

    pub(crate) fn street(&self, street: usize) -> &StreetConfig {
        match street {
            0 => &self.flop,
            1 => &self.turn,
            _ => &self.river,
        }
    }
}
