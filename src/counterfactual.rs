//! Counterfactual interventions for L1 upper-bound screening:
//! - `--act-cost action[:module.py:line[-line]]=factor` scales successful action tick costs.
//! - `--poll-ripe module.py:line` immediately runs native crop maturation on unripe crops
//!   when `can_harvest()` executes at that line.
//!
//! When disabled (`Execution::counterfactual` is `None`), neither the VM bytecode loop nor
//! normal runs incur any allocation or branching overhead beyond a single `Option` check at
//! world side-effect commits.
use crate::{
    ast::builtin,
    vm::{Location, Vm},
};
use serde_json::{Map, Value as Json, json};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub module_lower: String,
    pub first_line: u32,
    pub last_line: u32,
}

impl Site {
    fn parse(module: &str, lines: &str) -> Result<Self, String> {
        let invalid = || format!("expected module.py:line or module.py:first-last: {module}:{lines}");
        if module.trim().is_empty()
            || module.contains('/')
            || module.contains('\\')
            || module.contains(':')
        {
            return Err(invalid());
        }
        let stem = module
            .strip_suffix(".py")
            .or_else(|| module.strip_suffix(".PY"))
            .unwrap_or(module);
        if stem.is_empty() {
            return Err(invalid());
        }
        let parts: Vec<&str> = lines.split('-').collect();
        if !(1..=2).contains(&parts.len()) {
            return Err(invalid());
        }
        let first_line: u32 = parts[0].parse().map_err(|_| invalid())?;
        let last_line: u32 = parts[parts.len() - 1].parse().map_err(|_| invalid())?;
        if first_line < 1 || last_line < first_line {
            return Err(invalid());
        }
        Ok(Self {
            module_lower: stem.to_ascii_lowercase(),
            first_line,
            last_line,
        })
    }

    #[inline]
    fn matches(&self, module_lower: &str, line: u32) -> bool {
        line >= self.first_line && line <= self.last_line && module_lower == self.module_lower
    }
}

#[derive(Clone, Debug)]
pub struct ActionRule {
    pub spec: String,
    pub hit_key: String,
    pub code: u16,
    pub site: Option<Site>,
    pub factor: f64,
}

#[derive(Clone, Debug)]
pub struct PollRule {
    pub spec: String,
    pub hit_key: String,
    pub site: Site,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub action_specs: Vec<String>,
    pub poll_specs: Vec<String>,
    pub vm_scale: Option<f64>,
    /// Stored in reverse input order so later rules override earlier ones,
    /// matching `Counterfactual.cs`.
    pub action_rules: Vec<ActionRule>,
    pub poll_rules: Vec<PollRule>,
    /// Bitmask of builtin codes present in `action_rules` for O(1) rejection.
    action_mask: u128,
}

fn action_code(name: &str) -> Option<u16> {
    Some(match name {
        "move" => builtin::MOVE,
        "swap" => builtin::SWAP,
        "plant" => builtin::PLANT,
        "harvest" => builtin::HARVEST,
        "till" => builtin::TILL,
        "use_item" => builtin::USE_ITEM,
        "unlock" => builtin::UNLOCK,
        "spawn_drone" => builtin::SPAWN_DRONE,
        _ => return None,
    })
}

impl Config {
    pub fn parse_vm_scale(spec: &str) -> Result<f64, String> {
        let factor: f64 = spec.parse().map_err(|_| {
            format!(
                "expected --vm-scale factor in [0.01, 10.0] (strictly positive): {spec}"
            )
        })?;
        if !factor.is_finite() || !(0.01..=10.0).contains(&factor) {
            return Err(format!(
                "expected --vm-scale factor in [0.01, 10.0] (strictly positive): {spec}"
            ));
        }
        Ok(factor)
    }

    pub fn parse(
        action_specs: &[String],
        poll_specs: &[String],
        vm_scale: Option<f64>,
    ) -> Result<Option<Self>, String> {
        if let Some(factor) = vm_scale
            && (!factor.is_finite() || !(0.01..=10.0).contains(&factor))
        {
            return Err(format!(
                "expected --vm-scale factor in [0.01, 10.0] (strictly positive): {factor}"
            ));
        }
        if action_specs.is_empty() && poll_specs.is_empty() && vm_scale.is_none() {
            return Ok(None);
        }
        let mut parsed_actions = Vec::with_capacity(action_specs.len());
        let mut action_mask = 0_u128;
        let mut seen = std::collections::HashSet::with_capacity(action_specs.len());
        for spec in action_specs {
            if !seen.insert(spec.as_str()) {
                return Err(format!("duplicate action cost: {spec}"));
            }
            let (lhs, rhs) = spec.split_once('=').ok_or_else(|| {
                format!("expected action[:module.py:line[-line]]=factor (nonnegative): {spec}")
            })?;
            if rhs.contains('=') {
                return Err(format!(
                    "expected action[:module.py:line[-line]]=factor (nonnegative): {spec}"
                ));
            }
            let factor: f64 = rhs.parse().map_err(|_| {
                format!("expected action[:module.py:line[-line]]=factor (nonnegative): {spec}")
            })?;
            if !factor.is_finite() || factor < 0.0 {
                return Err(format!(
                    "expected action[:module.py:line[-line]]=factor (nonnegative): {spec}"
                ));
            }
            let target: Vec<&str> = lhs.split(':').collect();
            let code = action_code(target[0]).ok_or_else(|| {
                format!("expected action[:module.py:line[-line]]=factor (nonnegative): {spec}")
            })?;
            let site = match target.as_slice() {
                [_] => None,
                [_, module, lines] => Some(Site::parse(module, lines)?),
                _ => {
                    return Err(format!(
                        "expected action[:module.py:line[-line]]=factor (nonnegative): {spec}"
                    ));
                }
            };
            if (code as u32) < 128 {
                action_mask |= 1_u128 << code;
            }
            parsed_actions.push(ActionRule {
                spec: spec.clone(),
                hit_key: format!("act_cost:{spec}"),
                code,
                site,
                factor,
            });
        }
        // Later rules take precedence over earlier rules.
        parsed_actions.reverse();

        let mut poll_rules = Vec::with_capacity(poll_specs.len());
        let mut seen_polls = std::collections::HashSet::with_capacity(poll_specs.len());
        for spec in poll_specs {
            if !seen_polls.insert(spec.as_str()) {
                return Err(format!("duplicate ripening site: {spec}"));
            }
            let parts: Vec<&str> = spec.split(':').collect();
            if parts.len() != 2 || parts[1].contains('-') {
                return Err(format!("expected module.py:line: {spec}"));
            }
            let site = Site::parse(parts[0], parts[1])?;
            poll_rules.push(PollRule {
                spec: spec.clone(),
                hit_key: format!("poll_ripe:{spec}"),
                site,
            });
        }

        Ok(Some(Self {
            action_specs: action_specs.to_vec(),
            poll_specs: poll_specs.to_vec(),
            vm_scale,
            action_rules: parsed_actions,
            poll_rules,
            action_mask,
        }))
    }

    pub fn from_json(value: &Json) -> Result<Option<Self>, String> {
        if value.is_null() {
            return Ok(None);
        }
        let object = value
            .as_object()
            .ok_or("counterfactual must be a JSON object")?;
        let read_list = |key: &str| -> Result<Vec<String>, String> {
            match object.get(key) {
                None | Some(Json::Null) => Ok(vec![]),
                Some(Json::Array(items)) => items
                    .iter()
                    .map(|item| {
                        item.as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| format!("counterfactual.{key} must contain strings"))
                    })
                    .collect(),
                _ => Err(format!("counterfactual.{key} must be an array")),
            }
        };
        let actions = read_list("act_cost")?;
        let polls = read_list("poll_ripe")?;
        let vm_scale = match object.get("vm_scale") {
            None | Some(Json::Null) => None,
            Some(Json::Number(n)) => Some(
                n.as_f64()
                    .ok_or("counterfactual.vm_scale must be a finite number")?,
            ),
            Some(Json::String(s)) => Some(Self::parse_vm_scale(s)?),
            _ => return Err("counterfactual.vm_scale must be a number".into()),
        };
        Self::parse(&actions, &polls, vm_scale)
    }

    pub fn rules_json(&self) -> Json {
        json!({
            "act_cost": self.action_specs,
            "poll_ripe": self.poll_specs,
            "vm_scale": self.vm_scale,
        })
    }
}

struct ModuleLines {
    name_lower: String,
    /// UTF-16 offset of the first code unit of each 1-based line.
    starts: Vec<i32>,
}

impl ModuleLines {
    fn from_source(name: &str, units: &[u16]) -> Self {
        let mut starts = vec![0_i32];
        for (i, &unit) in units.iter().enumerate() {
            if unit == 10 {
                starts.push((i + 1) as i32);
            }
        }
        Self {
            name_lower: name.to_ascii_lowercase(),
            starts,
        }
    }

    #[inline]
    fn line_at(&self, offset: i32) -> u32 {
        let clamped = offset.max(0);
        let idx = self.starts.partition_point(|&start| start <= clamped);
        idx.max(1) as u32
    }
}

pub struct Counterfactual {
    config: Arc<Config>,
    action_hits: Vec<u64>,
    poll_hits: Vec<u64>,
    modules: HashMap<u32, ModuleLines>,
    node_lines: HashMap<(u32, usize), u32>,
}

impl Counterfactual {
    pub fn new(config: Arc<Config>) -> Self {
        let action_hits = vec![0; config.action_rules.len()];
        let poll_hits = vec![0; config.poll_rules.len()];
        Self {
            config,
            action_hits,
            poll_hits,
            modules: HashMap::new(),
            node_lines: HashMap::new(),
        }
    }

    #[inline]
    pub fn has_poll_rules(&self) -> bool {
        !self.config.poll_rules.is_empty()
    }

    #[inline]
    pub fn tracks_action(&self, code: u16) -> bool {
        (code as u32) < 128 && (self.config.action_mask & (1_u128 << code)) != 0
    }

    fn resolve_site(&mut self, vm: &Vm, location: Location) -> Option<(&str, u32)> {
        let module_id = location.module;
        if !self.modules.contains_key(&module_id) {
            let code = vm.codes.get(module_id as usize)?;
            let units = vm
                .sources
                .get(code.name.as_ref())
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            self.modules
                .insert(module_id, ModuleLines::from_source(code.name.as_ref(), units));
        }
        let node_idx = location.node.index();
        let line = if let Some(&cached) = self.node_lines.get(&(module_id, node_idx)) {
            cached
        } else {
            let start = vm
                .codes
                .get(module_id as usize)?
                .program
                .nodes
                .get(node_idx)?
                .start;
            let line = self.modules[&module_id].line_at(start);
            self.node_lines.insert((module_id, node_idx), line);
            line
        };
        Some((self.modules[&module_id].name_lower.as_str(), line))
    }

    /// Scales `ticks` for a successful action when a rule matches.
    /// Failed actions (`failed_bool == true`, i.e. returned `False`) keep their native cost.
    pub fn charge(
        &mut self,
        vm: &Vm,
        code: u16,
        location: Option<Location>,
        ticks: f64,
        failed_bool: bool,
    ) -> Result<f64, String> {
        if ticks <= 0.0 || !self.tracks_action(code) || (code != builtin::SPAWN_DRONE && failed_bool)
        {
            return Ok(ticks);
        }
        let mut resolved: Option<(String, u32)> = None;
        for idx in 0..self.config.action_rules.len() {
            if self.config.action_rules[idx].code != code {
                continue;
            }
            if self.config.action_rules[idx].site.is_some() {
                let Some(loc) = location else {
                    continue;
                };
                if resolved.is_none() {
                    let Some((m, l)) = self.resolve_site(vm, loc) else {
                        continue;
                    };
                    resolved = Some((m.to_owned(), l));
                }
                let (m, l) = resolved.as_ref().unwrap();
                if !self.config.action_rules[idx]
                    .site
                    .as_ref()
                    .unwrap()
                    .matches(m, *l)
                {
                    continue;
                }
            }
            self.action_hits[idx] += 1;
            let factor = self.config.action_rules[idx].factor;
            if factor == 1.0 {
                return Ok(ticks);
            }
            let scaled = ticks * factor;
            if !scaled.is_finite() || scaled >= i32::MAX as f64 {
                return Err(format!(
                    "scaled action exceeds the tick range: {}",
                    self.config.action_rules[idx].spec
                ));
            }
            return Ok(scaled.round().max(1.0));
        }
        Ok(ticks)
    }

    /// Returns the index of the first matching `--poll-ripe` rule at `location`.
    pub fn match_poll_ripe(&mut self, vm: &Vm, location: Option<Location>) -> Option<usize> {
        if self.config.poll_rules.is_empty() {
            return None;
        }
        let loc = location?;
        let (mod_name, line) = self.resolve_site(vm, loc)?;
        let mod_owned = mod_name.to_owned();
        self.config
            .poll_rules
            .iter()
            .position(|rule| rule.site.matches(&mod_owned, line))
    }

    pub fn record_poll_hit(&mut self, index: usize) {
        self.poll_hits[index] += 1;
    }

    pub fn rules_json(&self) -> Json {
        self.config.rules_json()
    }

    pub fn hits_json(&self) -> Json {
        let mut map = Map::new();
        // Emit action hits in original CLI declaration order, matching Counterfactual.cs.
        for (idx, rule) in self.config.action_rules.iter().enumerate().rev() {
            *map.entry(rule.hit_key.clone()).or_insert(json!(0)) =
                json!(map.get(&rule.hit_key).and_then(Json::as_u64).unwrap_or(0) + self.action_hits[idx]);
        }
        for (idx, rule) in self.config.poll_rules.iter().enumerate() {
            *map.entry(rule.hit_key.clone()).or_insert(json!(0)) =
                json!(map.get(&rule.hit_key).and_then(Json::as_u64).unwrap_or(0) + self.poll_hits[idx]);
        }
        Json::Object(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_global_and_ranged_action_rules_with_last_win_priority() {
        let cfg = Config::parse(
            &[
                "move=0.5".into(),
                "move:lb_dinosaur.py:10-200=0.05".into(),
                "swap:LB_Cactus.py:42=0".into(),
            ],
            &["lb_hay_single.py:12".into()],
            Some(0.5),
        )
        .unwrap()
        .unwrap();
        assert_eq!(cfg.vm_scale, Some(0.5));
        assert_eq!(cfg.action_rules.len(), 3);
        // Reversed: last rule appears first.
        assert_eq!(cfg.action_rules[0].spec, "swap:LB_Cactus.py:42=0");
        assert_eq!(cfg.action_rules[1].spec, "move:lb_dinosaur.py:10-200=0.05");
        assert_eq!(cfg.action_rules[2].spec, "move=0.5");
        assert_eq!(cfg.poll_rules.len(), 1);
        assert_eq!(cfg.poll_rules[0].site.module_lower, "lb_hay_single");
        assert_eq!(cfg.poll_rules[0].site.first_line, 12);
    }

    #[test]
    fn rejects_invalid_specs() {
        assert!(Config::parse(&["unknown=0.5".into()], &[], None).is_err());
        assert!(Config::parse(&["move=-1".into()], &[], None).is_err());
        assert!(Config::parse(&["move:dir/a.py:1=0.5".into()], &[], None).is_err());
        assert!(Config::parse(&["move:a.py:10-5=0.5".into()], &[], None).is_err());
        assert!(Config::parse(&[], &["a.py:1-2".into()], None).is_err());
        assert!(Config::parse(&[], &[], Some(0.0)).is_err());
        assert!(Config::parse(&[], &[], Some(-0.5)).is_err());
        assert!(Config::parse(&[], &[], Some(20.0)).is_err());
        assert!(Config::parse(&[], &[], Some(0.25)).unwrap().is_some());
    }

    #[test]
    fn line_lookup_handles_crlf_and_lf() {
        let text = "a = 1\r\nb = 2\nc = 3";
        let units: Vec<u16> = text.encode_utf16().collect();
        let ml = ModuleLines::from_source("test", &units);
        assert_eq!(ml.line_at(0), 1);
        assert_eq!(ml.line_at(5), 1);
        assert_eq!(ml.line_at(7), 2);
        assert_eq!(ml.line_at(13), 3);
    }
}
