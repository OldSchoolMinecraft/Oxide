//! EntityPlayer.swingItem/updatePlayerActionState and EntityLiving.getSwingProgress.
#[derive(Default)]
pub struct Clicks {
    since_click: u8,
    miss_delay: u8,
}
impl Clicks {
    pub fn note_click(&mut self) {
        self.since_click = 0;
    }
    pub fn left_click(&mut self, miss: bool) -> bool {
        self.note_click();
        if self.miss_delay > 0 {
            return false;
        }
        if miss {
            self.miss_delay = 10;
        }
        true
    }
    pub fn can_mine(&self) -> bool {
        self.miss_delay == 0
    }
    pub fn tick(&mut self, held: bool, miss: bool) -> bool {
        if held {
            self.miss_delay = self.miss_delay.saturating_sub(1);
        } else {
            self.miss_delay = 0;
        }
        self.since_click = self.since_click.saturating_add(1);
        held && self.since_click >= 5 && self.left_click(miss)
    }
}

const SWING_TICKS: i16 = 8;

#[derive(Clone, Copy, Default)]
pub struct Swing {
    counter: i16,
    active: bool,
    previous: f32,
    current: f32,
    /// Ticks haste or mining fatigue adds to a swing (`Effects::swing`).
    pub drag: i16,
}
impl Swing {
    #[cfg(test)]
    pub fn fixed(progress: f32) -> Self {
        Self {
            previous: progress,
            current: progress,
            ..Self::default()
        }
    }
    pub fn start(&mut self) {
        self.counter = -1;
        self.active = true;
    }
    pub fn tick(&mut self) {
        self.previous = self.current;
        let ticks = (SWING_TICKS + self.drag).max(1);
        if self.active {
            self.counter += 1;
            if self.counter >= ticks {
                self.counter = 0;
                self.active = false;
            }
        } else {
            self.counter = 0;
        }
        self.current = f32::from(self.counter) / f32::from(ticks);
    }
    pub fn sample(&self, partial: f32) -> f32 {
        let mut difference = self.current - self.previous;
        if difference < 0. {
            difference += 1.;
        }
        self.previous + difference * partial.clamp(0., 1.)
    }
}

#[cfg(test)]
mod tests;
