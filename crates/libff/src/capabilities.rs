use std::collections::BTreeSet;

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Edition {
    Free,
    Pro,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Capability {
    BasicProbe,
    BasicTranscode,
    BasicPlayback,
    BatchProcessing,
    HardwareAcceleration,
    PdfProcessing,
    IconPackGeneration,
    MetadataInspection,
    SmartEncoding,
    MediaQualityControl,
    ProfessionalInspector,
    VisualWorkflow,
    AdvancedAutomation,
    HardSubtitles,
    WatermarkOverlay,
    MediaCompose,
}

impl Capability {
    pub fn id(self) -> &'static str {
        match self {
            Self::BasicProbe => "basic_probe",
            Self::BasicTranscode => "basic_transcode",
            Self::BasicPlayback => "basic_playback",
            Self::BatchProcessing => "batch_processing",
            Self::HardwareAcceleration => "hardware_acceleration",
            Self::PdfProcessing => "pdf_processing",
            Self::IconPackGeneration => "icon_pack_generation",
            Self::MetadataInspection => "metadata_inspection",
            Self::SmartEncoding => "smart_encoding",
            Self::MediaQualityControl => "media_quality_control",
            Self::ProfessionalInspector => "professional_inspector",
            Self::VisualWorkflow => "visual_workflow",
            Self::AdvancedAutomation => "advanced_automation",
            Self::HardSubtitles => "hard_subtitles",
            Self::WatermarkOverlay => "watermark_overlay",
            Self::MediaCompose => "media_compose",
        }
    }

    pub fn is_pro_only(self) -> bool {
        !matches!(
            self,
            Self::BasicProbe
                | Self::BasicTranscode
                | Self::BasicPlayback
                | Self::BatchProcessing
                | Self::HardwareAcceleration
                | Self::PdfProcessing
                | Self::IconPackGeneration
                | Self::MetadataInspection
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapabilityRegistry {
    edition: Edition,
    enabled: BTreeSet<Capability>,
}

impl CapabilityRegistry {
    pub fn for_edition(edition: Edition) -> Self {
        let mut enabled = BTreeSet::from([
            Capability::BasicProbe,
            Capability::BasicTranscode,
            Capability::BasicPlayback,
            Capability::BatchProcessing,
            Capability::HardwareAcceleration,
            Capability::PdfProcessing,
            Capability::IconPackGeneration,
            Capability::MetadataInspection,
        ]);
        if edition == Edition::Pro {
            enabled.extend([
                Capability::SmartEncoding,
                Capability::MediaQualityControl,
                Capability::ProfessionalInspector,
                Capability::VisualWorkflow,
                Capability::AdvancedAutomation,
                Capability::HardSubtitles,
                Capability::WatermarkOverlay,
                Capability::MediaCompose,
            ]);
        }
        Self { edition, enabled }
    }

    pub fn edition(&self) -> Edition {
        self.edition
    }

    pub fn allows(&self, capability: Capability) -> bool {
        self.enabled.contains(&capability)
    }

    pub fn require(&self, capability: Capability) -> Result<()> {
        if self.allows(capability) {
            Ok(())
        } else {
            Err(Error::unsupported(format!(
                "能力未授权 / Capability is unavailable: {capability:?}"
            )))
        }
    }

    pub fn enabled(&self) -> impl Iterator<Item = Capability> + '_ {
        self.enabled.iter().copied()
    }
}
