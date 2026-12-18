use super::*;
use crate::{
    numeric::Duration,
    stock::Stock,
    surface::{Event as WorldEvent, World},
};
use std::collections::{BTreeMap, VecDeque};
impl World {
    pub fn mining_explosion_energy(&self) -> Result<f32> {
        let factor = self.math.pow_single(
            1.3_f32,
            self.num_unlocked("dynamite").wrapping_sub(1).max(0) as f32,
        )?;
        Ok((1000.0 * factor as f64) as f32)
    }
    pub fn explode_mining(
        &mut self,
        p: Point,
        energy: f32,
        spread: f32,
        collect: bool,
    ) -> Result<()> {
        let mut drops = Stock::empty(self.stock.items.len());
        let mut clear = vec![];
        let mut amounts = BTreeMap::from([(p, energy)]);
        let mut queue = VecDeque::from([p]);
        while let Some(point) = queue.pop_front() {
            let ground = self.mining_ground(point)?;
            let value = amounts[&point];
            amounts.insert(point, f32::NAN);
            let mut remaining = (value as f64 - ground.hardness as f64) as f32;
            let present = self
                .underground
                .chunk(point.z)
                .unwrap()
                .present(point, self.size);
            if remaining >= 0.0 && present {
                if point != p {
                    let dynamite = self
                        .at(point.column())
                        .entity
                        .and_then(|id| self.entity(id))
                        .is_some_and(|e| self.entity_def(e).name == "dynamite")
                        && self.at(point.column()).depth == point.z;
                    if dynamite || is_mine(&ground) || ground.is("soot") {
                        remaining = energy;
                    }
                }
                if collect {
                    clear.push((point.column(), point.z));
                } else {
                    self.clear_mining_with_caveins(point.column(), point.z)?;
                }
            }
            let shared = (remaining as f64 * spread as f64) as f32;
            if shared <= 0.0 {
                continue;
            }
            for d in NEIGHBORS4
                .into_iter()
                .chain([Point::new(0, 0, 1), Point::new(0, 0, -1)])
            {
                let neighbor = point.offset(d);
                if self.size.contains(neighbor.column()) && neighbor.z >= 0 {
                    let amount = amounts.entry(neighbor).or_insert_with(|| {
                        queue.push_back(neighbor);
                        0.0
                    });
                    if !amount.is_nan() {
                        *amount = (*amount as f64 + shared as f64) as f32;
                    }
                }
            }
        }
        if collect {
            for &(position, depth) in &clear {
                for z in self.at(position).depth..depth {
                    let point = Point::new(position.x, position.y, z);
                    if point != p {
                        let ground = self.mining_ground(point)?;
                        let item = self.mining_ground_drops(&ground)?;
                        drops.add(Some(&item));
                    }
                }
                self.clear_mining_ground(position, depth)?;
            }
            for (position, depth) in clear {
                self.clear_mining_with_caveins(position, depth)?;
            }
            self.collect(drops)?;
        }
        Ok(())
    }
    fn mining_ground_drops(&self, ground: &Ground) -> Result<Stock> {
        let definition = ground
            .definition
            .as_deref()
            .and_then(|n| self.catalogue.grounds.get(n))
            .ok_or_else(|| Error("NullReferenceException".into()))?;
        let mut stock = Stock::empty(self.stock.items.len());
        if let Some(id) = if matches!(
            ground.variant,
            Variant::TreasureCleared | Variant::TreasureBroken
        ) {
            Some(0)
        } else {
            definition.drop_item
        } {
            let level = self.num_unlocked(&definition.yield_upgrade);
            let factor = if definition.yield_upgrade.is_empty() {
                1
            } else {
                1_i32
                    .wrapping_shl(if definition.yield_upgrade == "ore_boost" {
                        level
                    } else {
                        level.wrapping_sub(1)
                    } as u32)
                    .max(1)
            };
            stock.items[id] = definition.drop_amount * factor as f64;
        }
        Ok(stock)
    }
    pub(crate) fn sweeper_on_dig(&mut self, _drone: usize, p: Position) -> Result<()> {
        let point = Point::new(p.x, p.y, self.at(p).depth);
        let ground = self.mining_ground(point)?;
        if ground.is("soot") {
            if self.mining.sweeper.strata.contains_key(&(point.z - 1)) {
                self.score_mining_sweeper(point.offset(Point::new(0, 0, -1)), true)?;
            }
            return Ok(());
        }
        if !ground.is("dynamite") {
            return Ok(());
        }
        if !self.mining.sweeper.strata.contains_key(&point.z) {
            self.mining.sweeper.generate(
                &mut self.underground,
                &mut self.random.worldgen,
                point,
                self.leaderboard_type == crate::assets::LeaderboardType::FarmResources,
            )?;
            if self.mining.sweeper.strata.len() == 1 {
                self.clock.schedule(
                    WorldEvent::Mining(Event::CheckMines),
                    Duration::from_seconds(0.1),
                );
            }
        }
        let ground = self.mining_ground(point)?;
        if is_mine(&ground) {
            return Ok(());
        }
        let size = self.size;
        self.underground
            .chunk_mut(point.z)
            .unwrap()
            .set_present(point, size, false);
        let map = self.mining.sweeper.strata[&point.z].neighbors.clone();
        if self.apply_mining_counter(&map, point)? == 0 {
            let mut visited = BTreeSet::from([point]);
            let mut queue: VecDeque<_> = neighbors8(p)
                .filter(|p| size.contains(*p))
                .map(|p| Point::new(p.x, p.y, point.z))
                .collect();
            while let Some(candidate) = queue.pop_front() {
                if !visited.insert(candidate) || self.underground.existing(candidate).is_none() {
                    continue;
                }
                let ground = self.mining_ground(candidate)?;
                if !ground.is("dynamite") {
                    continue;
                }
                self.clear_mining_with_caveins(candidate.column(), candidate.z)?;
                if is_mine(&ground) || map[size.index(candidate.column())] > 0 {
                    continue;
                }
                for neighbor in neighbors8(candidate.column()) {
                    let neighbor = Point::new(neighbor.x, neighbor.y, candidate.z);
                    if !visited.contains(&neighbor) && size.contains(neighbor.column()) {
                        queue.push_back(neighbor);
                    }
                }
            }
        }
        let stratum = self.mining.sweeper.strata.get_mut(&point.z).unwrap();
        stratum.revealed_duds += 1;
        let complete = stratum.revealed_duds >= size.width * size.height - stratum.mine_count;
        let factor = 1_i32
            .wrapping_shl(self.num_unlocked("dynamite").wrapping_sub(1) as u32)
            .max(1) as f64;
        self.collect_mining_item("dynamite", factor.ceil())?;
        if complete {
            self.score_mining_sweeper(point, false)?;
        }
        Ok(())
    }
    fn apply_mining_counter(&mut self, map: &[i32], p: Point) -> Result<i32> {
        let below = p.offset(Point::new(0, 0, 1));
        if !self.mining_ground(below)?.is("soot") {
            return Ok(0);
        }
        let mut unrevealed = false;
        let size = self.size;
        for neighbor in neighbors8(p.column()).filter(|p| size.contains(*p)) {
            let above = Point::new(neighbor.x, neighbor.y, p.z);
            let ground = self.mining_ground(above)?;
            let present = self.underground.chunk(p.z).unwrap().present(above, size);
            let hidden = ground.is("dynamite") && present;
            unrevealed |= hidden;
            if hidden || map[size.index(neighbor)] != 0 {
                continue;
            }
            let target = above.offset(Point::new(0, 0, 1));
            if !self.mining_ground(target)?.is("soot") {
                continue;
            }
            let hidden = neighbors8(neighbor).filter(|p| size.contains(*p)).any(|p| {
                let p = Point::new(p.x, p.y, above.z);
                self.underground
                    .existing(p)
                    .is_some_and(|g| g.is("dynamite"))
            });
            let variant = Variant::Soot(if hidden { 1 } else { 0 });
            let ground = self.underground.at_mut_existing(target);
            if ground.variant != variant {
                ground.set_variant(variant);
                self.underground.mark_changed(neighbor);
            }
        }
        let count = map[size.index(p.column())];
        self.underground
            .at_mut_existing(below)
            .set_variant(Variant::Soot(if count <= 0 {
                u8::from(unrevealed)
            } else {
                (count + 1) as u8
            }));
        if count > 0 {
            self.underground.mark_changed(p.column());
        }
        Ok(count)
    }
    pub fn score_mining_sweeper(&mut self, p: Point, explode: bool) -> Result<()> {
        if !self.mining.sweeper.strata.contains_key(&p.z) {
            return Ok(());
        }
        let mut count = 0;
        for x in 0..self.size.width {
            for y in 0..self.size.height {
                let point = Point::new(x, y, p.z);
                if !self.underground.existing(point).is_some_and(is_mine) {
                    continue;
                }
                let exposed = !neighbors8(point.column()).any(|n| {
                    n != p.column()
                        && self
                            .underground
                            .existing(Point::new(n.x, n.y, p.z))
                            .is_some_and(|g| !is_mine(g))
                });
                if exposed {
                    count += 1;
                }
            }
        }
        let factor = 1_i32
            .wrapping_shl(self.num_unlocked("dynamite").wrapping_sub(1) as u32)
            .max(1) as f64;
        self.collect_mining_item("dynamite", (count as f64 * count as f64 * factor).ceil())?;
        if explode {
            self.explode_mining(p, 1000.0, 0.2_f32, false)?;
        } else {
            for x in 0..self.size.width {
                for y in 0..self.size.height {
                    self.clear_mining_with_caveins(Position::new(x, y), p.z + 1)?;
                    let below = Point::new(x, y, p.z + 1);
                    if self.mining_ground(below)?.is("soot") {
                        self.underground
                            .at_mut_existing(below)
                            .set_variant(Variant::Soot(0));
                        self.underground.mark_changed(below.column());
                    }
                }
            }
        }
        #[cfg(feature = "ordinary-farm")]
        if !explode {
            self.controller_events.achievement("DYNAMITE_OPTIMAL");
            if self.size.width == 32 && self.size.height == 32 && p.z >= 600 {
                self.controller_events.achievement("DYNAMITE_MAX_OPTIMAL");
            }
        }
        self.mining.sweeper.remove(p.z);
        Ok(())
    }
    pub(crate) fn check_mining_mines(&mut self) -> Result<()> {
        let depths = self.mining.sweeper.keys().collect::<Vec<_>>();
        for depth in depths {
            let map = self.mining.sweeper.strata[&depth].neighbors.clone();
            for (i, &count) in map.iter().enumerate() {
                if count >= 0 {
                    continue;
                }
                let point = Point::new(
                    i as i32 % self.size.width,
                    i as i32 / self.size.width,
                    depth,
                );
                if !self
                    .underground
                    .existing(point)
                    .is_some_and(|g| g.is("dynamite") && g.variant == Variant::Original)
                {
                    self.score_mining_sweeper(point, true)?;
                    break;
                }
            }
        }
        if !self.mining.sweeper.strata.is_empty() {
            self.clock.schedule(
                WorldEvent::Mining(Event::CheckMines),
                Duration::from_seconds(0.1),
            );
        }
        Ok(())
    }
}
