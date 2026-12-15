//! Nether portals in native singleplayer: BlockPortal lighting inside an obsidian frame and
//! going out when the frame breaks, and the Teleporter that finds or builds the portal at the
//! other end.
use crate::{
    biome::JavaRandom,
    block,
    block_update::{Blocks, Level, solid},
};
use glam::{DVec3, IVec3};

impl<L: Level> Blocks<'_, L> {
    /// BlockPortal.tryToCreatePortal: fire at `p` inside an empty two by three obsidian frame
    /// fills it with portal.
    pub(crate) fn try_portal(&mut self, mut p: IVec3) -> bool {
        let mut obsidian = |q: IVec3| self.id(q) == block::OBSIDIAN;
        let dx = i32::from(obsidian(p - IVec3::X) || obsidian(p + IVec3::X));
        let dz = i32::from(obsidian(p - IVec3::Z) || obsidian(p + IVec3::Z));
        if dx == dz {
            return false;
        }
        let along = IVec3::new(dx, 0, dz);
        if self.air(p - along) {
            p -= along;
        }
        for i in -1..=2 {
            for j in -1..=3 {
                let side = i == -1 || i == 2;
                let end = j == -1 || j == 3;
                if side && end {
                    continue;
                }
                let id = self.id(p + along * i + IVec3::Y * j);
                if side || end {
                    if id != block::OBSIDIAN {
                        return false;
                    }
                } else if id != block::AIR && id != block::FIRE {
                    return false;
                }
            }
        }
        self.editing = true;
        for i in 0..2 {
            for j in 0..3 {
                self.set_notify(p + along * i + IVec3::Y * j, block::PORTAL);
            }
        }
        self.editing = false;
        true
    }

    /// BlockPortal.onNeighborBlockChange: the portal goes out unless its column stands three
    /// high on obsidian under obsidian, along one side of a frame.
    pub(crate) fn portal_changed(&mut self, p: IVec3) {
        let at = |y: i32| IVec3::new(p.x, y, p.z);
        let across_x =
            self.id(p - IVec3::X) == block::PORTAL || self.id(p + IVec3::X) == block::PORTAL;
        let side = if across_x { IVec3::X } else { IVec3::Z };
        let mut bottom = p.y;
        while self.id(at(bottom - 1)) == block::PORTAL {
            bottom -= 1;
        }
        if self.id(at(bottom - 1)) != block::OBSIDIAN {
            return self.set_notify(p, block::AIR);
        }
        let mut up = 1;
        while up < 4 && self.id(at(bottom + up)) == block::PORTAL {
            up += 1;
        }
        if up != 3 || self.id(at(bottom + up)) != block::OBSIDIAN {
            return self.set_notify(p, block::AIR);
        }
        let across_z =
            self.id(p - IVec3::Z) == block::PORTAL || self.id(p + IVec3::Z) == block::PORTAL;
        let framed = |w: &mut Self, a: IVec3, b: IVec3| {
            w.id(a) == block::OBSIDIAN && w.id(b) == block::PORTAL
        };
        if across_x && across_z
            || !framed(self, p + side, p - side) && !framed(self, p - side, p + side)
        {
            self.set_notify(p, block::AIR);
        }
    }

    /// Teleporter.func_4106_b: the nearest portal within 128 blocks across of `at` (posX,
    /// posY as Minecraft.usePortal left it, posZ), and the feet of whoever comes out of it.
    pub(crate) fn find_portal(&mut self, at: DVec3) -> Option<DVec3> {
        let (fx, fz) = (at.x.floor() as i32, at.z.floor() as i32);
        let mut best: Option<(f64, IVec3)> = None;
        let priority = |p: IVec3| (p.x, p.z, std::cmp::Reverse(p.y));
        for cx in (fx - 128).div_euclid(16)..=(fx + 128).div_euclid(16) {
            for cz in (fz - 128).div_euclid(16)..=(fz + 128).div_euclid(16) {
                let chunk = self.level.chunk((cx, cz));
                for &local in &chunk.portals {
                    let p = local + IVec3::new(cx * 16, 0, cz * 16);
                    if !(fx - 128..=fx + 128).contains(&p.x)
                        || !(fz - 128..=fz + 128).contains(&p.z)
                        || p.y > 0 && chunk.block_id(local - IVec3::Y) == block::PORTAL
                    {
                        continue;
                    }
                    let delta = p.as_dvec3() + DVec3::splat(0.5) - at;
                    let d = delta.x * delta.x + delta.y * delta.y + delta.z * delta.z;
                    if best.is_none_or(|(b, previous)| {
                        d < b || d == b && priority(p) < priority(previous)
                    }) {
                        best = Some((d, p));
                    }
                }
            }
        }
        let (_, p) = best?;
        let mut spot = p.as_dvec3() + DVec3::splat(0.5);
        for (offset, shift) in [
            (-IVec3::X, -DVec3::X),
            (IVec3::X, DVec3::X),
            (-IVec3::Z, -DVec3::Z),
            (IVec3::Z, DVec3::Z),
        ] {
            if self.id(p + offset) == block::PORTAL {
                spot += shift * 0.5;
            }
        }
        Some(spot)
    }

    /// Teleporter.func_4108_c: a portal at the nearest ground within 16 blocks of `at` with
    /// room for a frame and space either side, else for the frame alone, else on a platform
    /// cut out between heights 70 and 118.
    pub(crate) fn make_portal(&mut self, at: DVec3, random: &mut JavaRandom) {
        let (fx, fy, fz) = (
            at.x.floor() as i32,
            at.y.floor() as i32,
            at.z.floor() as i32,
        );
        let mut best = -1.;
        let (mut found, mut facing) = (IVec3::new(fx, fy, fz), 0);
        let start = random.int(4) as i32;
        // Orientation `d`: along X or Z, and which way.
        let turn = |d: i32, flip: bool| {
            let (mut a, mut b) = (d % 2, 1 - d % 2);
            if flip && d % 4 >= 2 {
                (a, b) = (-a, -b);
            }
            (a, b)
        };
        for wide in [true, false] {
            if !wide && best >= 0. {
                break;
            }
            for x in fx - 16..=fx + 16 {
                let dx = f64::from(x) + 0.5 - at.x;
                for z in fz - 16..=fz + 16 {
                    let dz = f64::from(z) + 0.5 - at.z;
                    let mut y = 127;
                    while y >= 0 {
                        if self.air(IVec3::new(x, y, z)) {
                            while y > 0 && self.air(IVec3::new(x, y - 1, z)) {
                                y -= 1;
                            }
                            let tries = if wide {
                                start..start + 4
                            } else {
                                start..start + 2
                            };
                            'orient: for d in tries {
                                let (a, b) = turn(d, wide);
                                let depth = if wide { 0..3 } else { 0..1 };
                                for i in depth {
                                    for j in 0..4 {
                                        for k in -1..4 {
                                            let q = IVec3::new(
                                                x + (j - 1) * a + i * b,
                                                y + k,
                                                z + (j - 1) * b - i * a,
                                            );
                                            let id = self.id(q);
                                            if k < 0 && !solid(id) || k >= 0 && id != block::AIR {
                                                break 'orient;
                                            }
                                        }
                                    }
                                }
                                let dy = f64::from(y) + 0.5 - at.y;
                                let d2 = dx * dx + dy * dy + dz * dz;
                                if best < 0. || d2 < best {
                                    best = d2;
                                    found = IVec3::new(x, y, z);
                                    facing = if wide { d % 4 } else { d % 2 };
                                }
                            }
                        }
                        y -= 1;
                    }
                }
            }
        }
        let (a, b) = turn(facing, true);
        if best < 0. {
            found.y = found.y.clamp(70, 118);
            for i in -1..=1 {
                for j in 1..3 {
                    for k in -1..3 {
                        let q = IVec3::new(
                            found.x + (j - 1) * a + i * b,
                            found.y + k,
                            found.z + (j - 1) * b - i * a,
                        );
                        let id = if k < 0 { block::OBSIDIAN } else { block::AIR };
                        self.set_notify(q, id);
                    }
                }
            }
        }
        let frame =
            |j: i32, k: i32| IVec3::new(found.x + (j - 1) * a, found.y + k, found.z + (j - 1) * b);
        for _ in 0..4 {
            self.editing = true;
            for j in 0..4 {
                for k in -1..4 {
                    let edge = j == 0 || j == 3 || k == -1 || k == 3;
                    let id = if edge { block::OBSIDIAN } else { block::PORTAL };
                    self.set_notify(frame(j, k), id);
                }
            }
            self.editing = false;
            for j in 0..4 {
                for k in -1..4 {
                    let q = frame(j, k);
                    let id = self.id(q);
                    self.notify_neighbours(q, id);
                }
            }
        }
    }
}
