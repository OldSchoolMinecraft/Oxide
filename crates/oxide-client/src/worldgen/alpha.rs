//! What Alpha 1.2.6's ChunkProviderGenerate.populate does its own way, for the `alpha` choice of
//! `terrain.generator`. The rest of it is `decoration::populate_climate`, which asks for these,
//! and its surfaces are `Generator::surface`'s. Checked against the game's own classes
//! (`tests/fixtures/worldgen-old`).
use crate::{
    biome::JavaRandom,
    block,
    block_update::{Blocks, Level, in_height, opaque},
    decoration::{BigTree, Tree},
    generation::Biome,
    rules::WorldGen,
};
use glam::IVec3;

/// The one kind of tree Alpha's populate grows in a chunk.
pub(super) enum Trees {
    /// WorldGenTrees.
    Oak,
    /// One WorldGenBigTree for them all, with the height it has kept (0 before its first tree).
    Big(i32),
}

impl Trees {
    /// populate's picking, before the first tree and whether or not there is one.
    pub(super) fn pick(biome: Biome, random: &mut JavaRandom) -> Self {
        let mut big = random.int(10) == 0;
        if biome == Biome::Rainforest && random.int(3) == 0 {
            big = true;
        }
        if big { Self::Big(0) } else { Self::Oak }
    }

    pub(super) fn grow<L: Level>(&mut self, w: &mut Blocks<L>, rules: &WorldGen, p: IVec3) {
        match self {
            // Its leaf distance is 5 after populate's func_517_a(1, 1, 1).
            Self::Big(kept) if rules.big_trees => {
                BigTree::grow_kept(w, p, 5, Some(kept));
            }
            _ => {
                w.tree(Tree::Oak, p);
            }
        }
    }
}

impl<L: Level> Blocks<'_, L> {
    /// WorldGenMinable and WorldGenClay of Alpha: as Beta's, but each sphere's edges are cast to
    /// int, not rounded down, so west and north of the middle of the world a vein is thinner.
    /// `from` is what is replaced and `to` by what. Clay looks for water where it starts. A vein
    /// the rules leave out (`placed` false) draws all the same.
    pub(super) fn alpha_vein(&mut self, p: IVec3, (from, to): (u8, u8), size: i32, placed: bool) {
        if to == block::CLAY && !crate::block_update::water(self.id(p)) {
            return;
        }
        let (a, b) = self.line(p, size);
        for i in 0..=size {
            let (c, rh, rv) = self.blob(a, b, i, size);
            if !placed {
                continue;
            }
            let reach = |k: usize, r: f64| (c[k] - r / 2.) as i32..=(c[k] + r / 2.) as i32;
            for x in reach(0, rh) {
                let nx = (f64::from(x) + 0.5 - c[0]) / (rh / 2.);
                for y in reach(1, rv) {
                    let ny = (f64::from(y) + 0.5 - c[1]) / (rv / 2.);
                    for z in reach(2, rh) {
                        let nz = (f64::from(z) + 0.5 - c[2]) / (rh / 2.);
                        let q = IVec3::new(x, y, z);
                        if nx * nx + ny * ny + nz * nz < 1. && self.id(q) == from {
                            self.set(q, to);
                        }
                    }
                }
            }
        }
    }

    /// WorldGenFlowers for a mushroom, whose BlockMushroom.canBlockStay of Alpha bears one step
    /// of light more than Beta's (13 at most).
    pub(super) fn alpha_mushrooms(&mut self, p: IVec3, id: u8) {
        for _ in 0..64 {
            let q = self.scatter(p, 8, 4);
            if self.air(q)
                && in_height(q)
                && self.full_light(q) <= 13
                && opaque(self.id(q - IVec3::Y))
            {
                self.set(q, id);
            }
        }
    }
}
