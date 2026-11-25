//! One immutable editor snapshot for disposable runs; workers always get a new world and VM.
use super::*;
use crate::ast::{Environment, Program};
use std::sync::Mutex;

pub struct PreparedWorkspace {
    assets: PathBuf,
    binding: PathBuf,
    catalogue: Arc<Catalogue>,
    pub(super) text: BTreeMap<String, String>,
    pub(super) utf16: Arc<BTreeMap<String, Vec<u16>>>,
    // Only the most recent entry is retained. Heap-bound bytecode and literal
    // objects are generated in the new VM on each start.
    last_entry: Mutex<Option<(String, Arc<Program>)>>,
}
pub(super) fn parse_entry(source: &[u16], env: &Environment) -> Result<Arc<Program>, parse::Error> {
    let program = parse::parse(source, env)?;
    parse::validate(&program)?;
    Ok(Arc::new(program))
}
impl PreparedWorkspace {
    pub fn new(
        assets: PathBuf,
        binding: PathBuf,
        text: BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let catalogue = LiveGame::read_catalogue(&assets, &binding)?;
        let utf16 = Arc::new(
            text.iter()
                .map(|(key, value)| (key.clone(), value.encode_utf16().collect()))
                .collect(),
        );
        Ok(Self {
            assets,
            binding,
            catalogue,
            text,
            utf16,
            last_entry: Mutex::new(None),
        })
    }
    pub fn open(
        self: &Arc<Self>,
        config: LiveConfig,
        installed_dlcs: u32,
        hats: &[String],
    ) -> Result<LiveGame, String> {
        if !matches!(
            config.scenario,
            Scenario::Leaderboard { .. } | Scenario::Simulate { .. }
        ) || config.assets != self.assets
            || config.binding != self.binding
        {
            return Err(
                "prepared workspace requires its original assets and a disposable scenario".into(),
            );
        }
        let mut game =
            LiveGame::from_catalogue(config, Arc::clone(&self.catalogue), installed_dlcs, hats)?;
        game.prepared = Some(Arc::clone(self));
        Ok(game)
    }
    pub(super) fn entry(
        &self,
        name: &str,
        source: &[u16],
        env: &Environment,
    ) -> Result<Arc<Program>, parse::Error> {
        let mut cached = self
            .last_entry
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some((key, program)) = cached.as_ref()
            && key == name
        {
            return Ok(Arc::clone(program));
        }
        let program = parse_entry(source, env)?;
        *cached = Some((name.to_owned(), Arc::clone(&program)));
        Ok(program)
    }
}
