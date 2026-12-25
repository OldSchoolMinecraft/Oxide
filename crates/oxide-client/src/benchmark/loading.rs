//! What loading costs and how soon it is done: the benchmark's record of the world filling
//! in after it opens, of the chunks in view that are not drawn yet, and of the work on
//! chunks each frame had to carry.
use super::*;

/// The chunk work of one frame on the game thread, in ms.
#[derive(Clone, Copy, Debug, Default)]
pub struct Work {
    /// Chunks joining and leaving the world.
    pub stream: f32,
    pub light: f32,
    /// Handing out meshing, taking meshes to the card, and letting them go.
    pub meshes: f32,
}

impl Work {
    pub fn of(stats: &FrameStats) -> Self {
        Self {
            stream: stats.local.stream_ms as f32,
            light: stats.local.light_ms as f32,
            meshes: stats.chunk_ms as f32,
        }
    }
    fn total(self) -> f32 {
        self.stream + self.light + self.meshes
    }
}

/// Frames of one stretch of the run: how long each was, and its chunk work.
#[derive(Debug, Default)]
pub struct Stretch {
    pub frames_ms: Vec<f32>,
    pub work: Vec<Work>,
    /// Chunks in view and not drawn, each time they were counted.
    pub missing: Vec<u32>,
}

impl Stretch {
    pub fn json(&self) -> Value {
        let part = |of: fn(Work) -> f32| {
            let values: Vec<f32> = self.work.iter().map(|&w| of(w)).collect();
            let s = Summary::of(&values);
            let over = |limit: f32| values.iter().filter(|&&v| v > limit).count();
            let r = |v: f64| (v * 1000.).round() / 1000.;
            json!({
                "total_ms": r(values.iter().map(|&v| f64::from(v)).sum()),
                "p50": r(s.p50_ms), "p99": r(s.p99_ms), "p99_9": r(s.p99_9_ms), "max": r(s.max_ms),
                "over_0_3": over(0.3), "over_1": over(1.),
            })
        };
        let missed = self.missing.iter().filter(|&&n| n > 0).count();
        let counted = self.missing.len().max(1) as f64;
        json!({
            "frames": Summary::of(&self.frames_ms).to_json(),
            "work_ms": {
                "all": part(Work::total),
                "stream": part(|w| w.stream),
                "light": part(|w| w.light),
                "meshes": part(|w| w.meshes),
            },
            "missing": {
                "counted": self.missing.len(),
                "share_of_time": missed as f64 / counted,
                "mean": self.missing.iter().map(|&n| f64::from(n)).sum::<f64>() / counted,
                "max": self.missing.iter().max(),
            },
        })
    }
}

/// How often the chunks in view are counted.
const COUNT: Duration = Duration::from_millis(20);

#[derive(Debug, Default)]
pub struct Loading {
    /// From the world opening until every chunk in view was drawn, and until nothing was
    /// left to mesh again either.
    pub drawn_s: Option<f64>,
    pub done_s: Option<f64>,
    pub stretch: Stretch,
    counted: Option<Instant>,
}

impl Loading {
    pub fn due(&mut self, now: Instant) -> bool {
        let due = self.counted.is_none_or(|last| now - last >= COUNT);
        if due {
            self.counted = Some(now);
        }
        due
    }
}

/// The chunks a view of `radius` about `centre` shows, as `LocalWorld` loads them.
pub fn in_view((cx, cz): (i32, i32), radius: i32) -> impl Iterator<Item = (i32, i32)> {
    (-radius..=radius)
        .flat_map(move |x| (-radius..=radius).map(move |z| (x, z)))
        .filter(move |&(x, z): &(i32, i32)| {
            radius <= 16
                || (x.abs() - 1).max(0).pow(2) + (z.abs() - 1).max(0).pow(2) <= radius * radius
        })
        .map(move |(x, z)| (cx + x, cz + z))
}

/// Copies a world's folder.
pub fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}
