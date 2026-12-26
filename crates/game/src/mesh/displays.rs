//! Where each display is on the sheet that `instruments` draws, and the panes that
//! show them.

use super::*;

/// Size of the sheet, in pixels.
pub const SHEET: [f32; 2] = [2048.0, 1024.0];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Display {
    Squad,
    Radar,
    /// The player's fighter.
    Own,
    Target,
    /// All the parts of the player's frigate.
    Systems,
    /// Speed, thrust and black hole.
    Strip,
    /// News and warnings.
    Banner,
}

impl Display {
    pub const ALL: [Display; 7] =
        [Display::Squad, Display::Radar, Display::Own, Display::Target, Display::Systems, Display::Strip, Display::Banner];

    /// Its corner on the sheet, then its size.
    pub fn spot(self) -> [f32; 4] {
        match self {
            Display::Squad => [0.0, 0.0, 512.0, 512.0],
            Display::Radar => [512.0, 0.0, 512.0, 512.0],
            Display::Own => [1024.0, 0.0, 512.0, 512.0],
            Display::Target => [1536.0, 0.0, 512.0, 512.0],
            Display::Systems => [0.0, 512.0, 768.0, 512.0],
            Display::Strip => [768.0, 512.0, 1024.0, 128.0],
            Display::Banner => [768.0, 640.0, 1024.0, 160.0],
        }
    }

    pub fn aspect(self) -> f32 {
        let [_, _, w, h] = self.spot();
        w / h
    }

    /// One metre high, around the origin, to be seen while looking forwards.
    pub fn pane(self) -> Vec<Vertex> {
        let mut b = Builder::default();
        let w = self.aspect() * 0.5;
        b.display([vec3(-w, 0.5, 0.0), vec3(w, 0.5, 0.0), vec3(w, -0.5, 0.0), vec3(-w, -0.5, 0.0)], self);
        b.out
    }
}

impl Builder {
    /// Shows a display between these corners: from the top left, clockwise.
    pub(super) fn display(&mut self, p: [Vec3; 4], what: Display) {
        let [x, y, w, h] = what.spot();
        let at = |dx: f32, dy: f32| [(x + w * dx) / SHEET[0], (y + h * dy) / SHEET[1], 1.0];
        let uv = [at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)];
        let n = (p[1] - p[0]).cross(p[3] - p[0]).normalized_or(Vec3::FORWARD);
        for i in [0, 1, 2, 0, 2, 3] {
            self.out.push(Vertex { pos: [p[i].x, p[i].y, p[i].z], normal: [n.x, n.y, n.z], color: uv[i], kind: (Paint::Display as u32 + self.tag) as f32 });
        }
    }
}
