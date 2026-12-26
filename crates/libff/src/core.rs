#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EngineIdentity {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl EngineIdentity {
    pub const CURRENT: Self = Self {
        major: 0,
        minor: 1,
        patch: 0,
    };

    pub const fn version(self) -> (u16, u16, u16) {
        (self.major, self.minor, self.patch)
    }
}
