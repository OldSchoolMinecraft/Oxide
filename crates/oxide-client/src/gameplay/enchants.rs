//! The enchantments an item stack carries: Release 1.0's `ench` list, packed into eight bytes
//! so that a stack stays a plain value to copy and compare. Beta's items have none.

/// Up to eight enchantments, each its number and its level, in the order they were put on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Enchants(u64);

impl Enchants {
    pub const NONE: Self = Self(0);
    const MOST: u32 = 8;

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// With one more, or the one of that number at another level: 1 to 7. A number Release 1.0
    /// has not, and a ninth enchantment, are left out.
    #[must_use]
    #[cfg(test)]
    pub fn with(self, id: u8, level: u8) -> Self {
        let mut all: Vec<(u8, u8)> = self.iter().filter(|(own, _)| *own != id).collect();
        all.push((id, level.min(7)));
        Self::of(all)
    }

    pub fn of(all: impl IntoIterator<Item = (u8, u8)>) -> Self {
        let mut packed = 0;
        for (at, (id, level)) in (all.into_iter())
            .filter(|(id, level)| Self::number(*id).is_some() && *level > 0)
            .take(Self::MOST as usize)
            .enumerate()
        {
            let number = Self::number(id).unwrap_or(0) as u64;
            packed |= (number << 3 | u64::from(level.min(7))) << (8 * at);
        }
        Self(packed)
    }

    /// Release 1.0's enchantments, each at its place here: five bits hold it.
    const NUMBERS: [u8; 17] = [0, 1, 2, 3, 4, 5, 6, 16, 17, 18, 19, 20, 21, 32, 33, 34, 35];

    fn number(id: u8) -> Option<usize> {
        Self::NUMBERS.iter().position(|own| *own == id)
    }

    /// Each enchantment's number, as Release 1.0 has it, and its level.
    pub fn iter(self) -> impl Iterator<Item = (u8, u8)> {
        (0..Self::MOST)
            .map(move |at| (self.0 >> (8 * at) & 255) as u8)
            .filter(|both| both & 7 != 0)
            .filter_map(|both| Some((*Self::NUMBERS.get(usize::from(both >> 3))?, both & 7)))
    }

    /// EnchantmentHelper.getEnchantmentLevel: 0 where it has not that one.
    pub fn level(self, id: u8) -> u8 {
        self.iter()
            .find(|(own, _)| *own == id)
            .map_or(0, |own| own.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enchantments_are_kept_in_order_and_told_by_number() {
        assert!(Enchants::NONE.is_empty() && Enchants::NONE.iter().next().is_none());
        let sword = Enchants::of([(16, 5), (19, 2), (20, 1)]);
        assert_eq!(
            sword.iter().collect::<Vec<_>>(),
            [(16, 5), (19, 2), (20, 1)]
        );
        assert_eq!(
            (sword.level(16), sword.level(0), sword.level(20)),
            (5, 0, 1)
        );
        // The first of all, at its least, is not nothing.
        let helmet = Enchants::of([(0, 1)]);
        assert!(!helmet.is_empty() && helmet.level(0) == 1);
        assert_eq!(sword.with(16, 3).iter().last(), Some((16, 3)));
        assert_eq!(Enchants::NONE.with(35, 3).level(35), 3);
        // What Release 1.0 does not have is not kept.
        assert!(Enchants::of([(48, 1), (62, 1), (5, 0)]).is_empty());
        for id in Enchants::NUMBERS {
            assert_eq!(Enchants::NONE.with(id, 5).level(id), 5);
        }
    }
}
