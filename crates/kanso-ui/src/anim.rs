//! Pure Rust spring physics for silky-smooth pop-out / reveal transitions.

/// Second-order damped harmonic oscillator (spring) for UI animations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    /// Snappy iOS-style spring with a subtle organic pop-out settle.
    #[must_use]
    pub const fn snappy(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 340.0,
            damping: 26.0,
        }
    }

    /// Sets the target value without resetting current position or velocity.
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Returns `true` while the spring is still moving toward `target`.
    #[must_use]
    pub fn is_animating(&self) -> bool {
        (self.target - self.value).abs() > 0.001 || self.velocity.abs() > 0.002
    }

    /// Advances the spring by `dt_sec` seconds (clamped for stability) and returns `true` if still active.
    pub fn step(&mut self, dt_sec: f32) -> bool {
        if !self.is_animating() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let dt = dt_sec.clamp(0.001, 0.033);
        // Semi-implicit Euler integration (two substeps for crisp high-stiffness stability).
        let sub_dt = dt * 0.5;
        for _ in 0..2 {
            let force = (self.target - self.value) * self.stiffness;
            let damping = self.velocity * self.damping;
            self.velocity += (force - damping) * sub_dt;
            self.value += self.velocity * sub_dt;
        }
        if !self.is_animating() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snappy_spring_converges_cleanly_to_target() {
        let mut s = Spring::snappy(0.0);
        assert!(!s.is_animating());

        s.set_target(1.0);
        assert!(s.is_animating());

        for _ in 0..90 {
            s.step(1.0 / 60.0);
        }
        assert!(!s.is_animating());
        assert!((s.value - 1.0).abs() < 1e-4);
    }
}
