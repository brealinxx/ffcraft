#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HardwareAcceleration {
    Auto,
    Software,
    Nvenc,
    Amf,
    MediaFoundation,
    D3d11va,
    Dxva2,
    Vaapi,
    VideoToolbox,
}

#[derive(Clone, Debug)]
pub struct HardwareDevice {
    pub name: String,
    pub acceleration: HardwareAcceleration,
    pub available: bool,
}

#[derive(Clone, Debug, Default)]
pub struct HardwareSupport {
    pub devices: Vec<HardwareDevice>,
}

impl HardwareSupport {
    pub fn software_only() -> Self {
        Self {
            devices: vec![HardwareDevice {
                name: "software".into(),
                acceleration: HardwareAcceleration::Software,
                available: true,
            }],
        }
    }

    pub fn has_hardware_encoder(&self) -> bool {
        self.devices
            .iter()
            .any(|d| d.available && d.acceleration != HardwareAcceleration::Software)
    }

    pub fn summary(&self) -> String {
        let hw: Vec<&str> = self
            .devices
            .iter()
            .filter(|d| d.available && d.acceleration != HardwareAcceleration::Software)
            .map(|d| d.name.as_str())
            .collect();
        if hw.is_empty() {
            "Software".into()
        } else {
            hw.join(" / ")
        }
    }
}
