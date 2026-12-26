#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodecFamily {
    H264,
    H265,
    Vp9,
    Av1,
    Aac,
    Mp3,
    Flac,
    Opus,
    Vorbis,
    Pcm,
    Mjpeg,
    Png,
    Webp,
    Gif,
}

#[derive(Clone, Debug)]
pub struct CodecCapability {
    pub family: CodecFamily,
    pub decoder: bool,
    pub encoder: bool,
    pub hardware: bool,
}
