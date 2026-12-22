//! Keyframe animations of a scene's parts and groups, which the Minecraft model formats carry.

use std::collections::BTreeMap;

/// Moments in seconds, in order, and the value at each one. Values run straight from key to key.
pub type Keys = Vec<(f64, [f64; 3])>;

/// How one bone moves away from its place in the model, around its own pivot.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Motion {
    /// Degrees around X, then Y, then Z, as `rot()` turns.
    pub rotation: Keys,
    /// Distance from rest, in scene units.
    pub position: Keys,
    /// Factor along each axis.
    pub scale: Keys,
}

/// A clip: what every bone does over the same stretch of time.
#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    /// Seconds.
    pub length: f64,
    /// Start over at the end, instead of stopping there.
    pub looped: bool,
    /// By the name of the part, or of a step of its group path.
    pub bones: BTreeMap<String, Motion>,
}

impl Motion {
    fn channels(&self) -> [&Keys; 3] {
        [&self.rotation, &self.position, &self.scale]
    }

    /// Time of the last key.
    pub(crate) fn end(&self) -> f64 {
        let last = self.channels().map(|keys| keys.last().map_or(0.0, |k| k.0));
        last.into_iter().fold(0.0, f64::max)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if self.channels().iter().all(|keys| keys.is_empty()) {
            return Err("no keys: pass rot=, pos= or scale= as [(time, x, y, z), ...]".into());
        }
        for keys in self.channels() {
            let sound = |(t, v): &(f64, [f64; 3])| {
                t.is_finite() && *t >= 0.0 && v.iter().all(|v| v.is_finite())
            };
            if !keys.iter().all(sound) {
                return Err("every key needs a time from 0 on and three finite values".into());
            }
            if let Some(w) = keys.windows(2).find(|w| w[1].0 <= w[0].0) {
                return Err(format!(
                    "the key at {} s has to come after the one at {} s",
                    w[1].0, w[0].0
                ));
            }
        }
        Ok(())
    }
}
