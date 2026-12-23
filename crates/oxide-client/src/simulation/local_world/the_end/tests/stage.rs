//! The End set up for the renderer's pictures of it (`render::renderer::tests::the_end`).
use super::*;

/// A new world whose player has just come into the End, and its folder, for the caller to
/// remove.
pub(crate) fn entered(name: &str) -> Result<(std::path::PathBuf, LocalWorld)> {
    let dir = folder(name);
    let mut world = open(&dir, &rules(true))?;
    world.enter_the_end()?;
    settle(&mut world)?;
    world.creative = true;
    Ok((dir, world))
}

pub(crate) fn crystals(world: &LocalWorld) -> Vec<DVec3> {
    (super::crystals(world).iter())
        .map(|id| world.entities[id].position)
        .collect()
}

pub(crate) fn dragon_at(world: &LocalWorld) -> Option<DVec3> {
    dragon(world).map(|(id, _)| world.entities[&id].position)
}

/// Puts the dragon somewhere, with so much of its health.
pub(crate) fn place_dragon(world: &mut LocalWorld, at: DVec3, health: i32) {
    let (id, _) = dragon(world).expect("a dragon");
    let entity = world.entities.get_mut(&id).expect("listed");
    (entity.position, entity.previous) = (at, at);
    entity.motion.velocity = DVec3::ZERO;
    entity.as_dragon_mut().expect("a dragon").health = health;
}

pub(crate) fn healed(world: &LocalWorld) -> bool {
    (world.entities.values()).any(|e| e.as_dragon().is_some_and(|d| d.crystal.is_some()))
}
