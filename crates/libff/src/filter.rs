#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FilterSpec {
    Scale {
        width: u32,
        height: u32,
    },
    FrameRate {
        frames_per_second: u32,
    },
    Crop {
        width: u32,
        height: u32,
        x: u32,
        y: u32,
    },
    PixelFormat {
        name: String,
    },
}

#[derive(Clone, Debug, Default)]
pub struct FilterChain {
    filters: Vec<FilterSpec>,
}

impl FilterChain {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, filter: FilterSpec) {
        self.filters.push(filter);
    }

    pub fn filters(&self) -> &[FilterSpec] {
        &self.filters
    }
}
