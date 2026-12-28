//! Minimal, zero-dependency Windows Imaging Component (WIC) image decoder.
//!
//! Uses standard Windows COM vtables (`IWICImagingFactory` -> `IWICBitmapDecoder` ->
//! `IWICBitmapFrameDecode` -> `IWICFormatConverter`) from built-in `windowscodecs.dll`
//! to natively decode JPEG XR (`.jxr` / `.wdp` / `.hdp`, including Windows HDR scRGB
//! screenshots with automatic filmic tone mapping) and other OS-installed image codecs
//! with zero extra runtime DLLs.
#![cfg(windows)]

use std::{
    ffi::c_void,
    io,
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
};

use windows_sys::Win32::{
    Foundation::RPC_E_CHANGED_MODE,
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
};
use windows_sys::core::GUID;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const WIC_DECODE_METADATA_CACHE_ON_DEMAND: u32 = 0;
const WIC_BITMAP_DITHER_NONE: u32 = 0;
const WIC_BITMAP_PALETTE_CUSTOM: u32 = 0;
const WIC_BITMAP_ENCODER_NO_CACHE: u32 = 2;

/// Maximum image dimension accepted to guard against malformed decompression bombs.
const MAX_WIC_DIM: u32 = 32_768;
const MAX_WIC_PIXELS: u64 = 160_000_000;

const GUID_CONTAINER_FORMAT_WMP: GUID = GUID {
    data1: 0x57A3_7CAA,
    data2: 0x367A,
    data3: 0x4540,
    data4: [0x91, 0x6B, 0xF1, 0x83, 0xC5, 0x09, 0x3A, 0x4B],
};
const GUID_WIC_PIXEL_FORMAT_24BPP_BGR: GUID = GUID {
    data1: 0x6FDD_C324,
    data2: 0x4E03,
    data3: 0x4BFE,
    data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x0C],
};
const GUID_WIC_PIXEL_FORMAT_32BPP_BGRA: GUID = GUID {
    data1: 0x6FDD_C324,
    data2: 0x4E03,
    data3: 0x4BFE,
    data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x0F],
};

const CLSID_WIC_IMAGING_FACTORY: GUID = GUID {
    data1: 0xCACA_F262,
    data2: 0x9370,
    data3: 0x4615,
    data4: [0xA1, 0x3B, 0x9F, 0x55, 0x39, 0xDA, 0x4C, 0x0A],
};
const IID_IWIC_IMAGING_FACTORY: GUID = GUID {
    data1: 0xEC5E_C8A9,
    data2: 0xC395,
    data3: 0x4314,
    data4: [0x9C, 0x77, 0x54, 0xD7, 0xA9, 0x35, 0xFF, 0x70],
};

const GUID_WIC_PIXEL_FORMAT_32BPP_RGBA: GUID = GUID {
    data1: 0xF5C7_AD2D,
    data2: 0x6A8D,
    data3: 0x43DD,
    data4: [0xA7, 0xA8, 0xA2, 0x99, 0x35, 0x26, 0x1A, 0xE9],
};
const GUID_WIC_PIXEL_FORMAT_128BPP_RGBA_FLOAT: GUID = GUID {
    data1: 0x6FDD_C324,
    data2: 0x4E03,
    data3: 0x4BFE,
    data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x1B],
};

const HDR_WIC_PIXEL_FORMATS: &[GUID] = &[
    // 128bppRGBAFloat
    GUID_WIC_PIXEL_FORMAT_128BPP_RGBA_FLOAT,
    // 128bppPRGBAFloat
    GUID {
        data1: 0x6FDD_C324,
        data2: 0x4E03,
        data3: 0x4BFE,
        data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x1A],
    },
    // 128bppRGBFloat
    GUID {
        data1: 0x6FDD_C324,
        data2: 0x4E03,
        data3: 0x4BFE,
        data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x19],
    },
    // 96bppRGBFloat
    GUID {
        data1: 0xE3FE_D78F,
        data2: 0xE8DB,
        data3: 0x4ACF,
        data4: [0x84, 0xC1, 0xE9, 0x7F, 0x61, 0x36, 0xB3, 0x27],
    },
    // 64bppRGBAHalf
    GUID {
        data1: 0x6FDD_C324,
        data2: 0x4E03,
        data3: 0x4BFE,
        data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x3A],
    },
    // 64bppPRGBAHalf
    GUID {
        data1: 0x58AD_26C2,
        data2: 0xC623,
        data3: 0x4D9D,
        data4: [0xB3, 0x20, 0x38, 0x7E, 0x49, 0xF8, 0xC4, 0x42],
    },
    // 64bppRGBHalf
    GUID {
        data1: 0x6FDD_C324,
        data2: 0x4E03,
        data3: 0x4BFE,
        data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x42],
    },
    // 48bppRGBHalf
    GUID {
        data1: 0x6FDD_C324,
        data2: 0x4E03,
        data3: 0x4BFE,
        data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x3B],
    },
    // 64bppRGBAFixedPoint
    GUID {
        data1: 0x6FDD_C324,
        data2: 0x4E03,
        data3: 0x4BFE,
        data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x1D],
    },
    // 128bppRGBAFixedPoint
    GUID {
        data1: 0x6FDD_C324,
        data2: 0x4E03,
        data3: 0x4BFE,
        data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x1E],
    },
    // 64bppRGBFixedPoint
    GUID {
        data1: 0x6FDD_C324,
        data2: 0x4E03,
        data3: 0x4BFE,
        data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x40],
    },
    // 64bppBGRAFixedPoint
    GUID {
        data1: 0x356D_E33C,
        data2: 0x54D2,
        data3: 0x4A23,
        data4: [0xBB, 0x04, 0x9B, 0x7B, 0xF9, 0xB1, 0xD4, 0x2D],
    },
    // 32bppRGBE
    GUID {
        data1: 0x6FDD_C324,
        data2: 0x4E03,
        data3: 0x4BFE,
        data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x3D],
    },
    // 32bppRGBA1010102XR
    GUID {
        data1: 0x00DE_6B9A,
        data2: 0xC101,
        data3: 0x434B,
        data4: [0xB5, 0x02, 0xD0, 0x16, 0x5E, 0xE1, 0x12, 0x2C],
    },
];

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

fn is_hdr_wic_format(fmt: &GUID) -> bool {
    HDR_WIC_PIXEL_FORMATS.iter().any(|g| guid_eq(g, fmt))
}

#[repr(C)]
struct IUnknownVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IWICImagingFactoryVtbl {
    base: IUnknownVtbl,
    create_decoder_from_filename: unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        *const GUID,
        u32,
        u32,
        *mut *mut IWICBitmapDecoder,
    ) -> i32,
    create_decoder_from_stream: *const c_void,
    create_decoder_from_file_handle: *const c_void,
    create_component_info: *const c_void,
    create_decoder: *const c_void,
    create_encoder: unsafe extern "system" fn(
        *mut c_void,
        *const GUID,
        *const GUID,
        *mut *mut IWICBitmapEncoder,
    ) -> i32,
    create_palette: *const c_void,
    create_format_converter:
        unsafe extern "system" fn(*mut c_void, *mut *mut IWICFormatConverter) -> i32,
    create_bitmap_scaler: *const c_void,
    create_bitmap_clipper: *const c_void,
    create_bitmap_flip_rotator: *const c_void,
    create_stream: unsafe extern "system" fn(*mut c_void, *mut *mut IWICStream) -> i32,
}

#[repr(C)]
struct IWICImagingFactory {
    vtbl: *const IWICImagingFactoryVtbl,
}

#[repr(C)]
struct IWICBitmapDecoderVtbl {
    base: IUnknownVtbl,
    query_capability: *const c_void,
    initialize: *const c_void,
    get_container_format: *const c_void,
    get_decoder_info: *const c_void,
    copy_palette: *const c_void,
    get_metadata_query_reader: *const c_void,
    get_preview: *const c_void,
    get_color_contexts: *const c_void,
    get_thumbnail: *const c_void,
    get_frame_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_frame: unsafe extern "system" fn(*mut c_void, u32, *mut *mut IWICBitmapFrameDecode) -> i32,
}

#[repr(C)]
struct IWICBitmapDecoder {
    vtbl: *const IWICBitmapDecoderVtbl,
}

#[repr(C)]
struct IWICBitmapSourceVtbl {
    base: IUnknownVtbl,
    get_size: unsafe extern "system" fn(*mut c_void, *mut u32, *mut u32) -> i32,
    get_pixel_format: unsafe extern "system" fn(*mut c_void, *mut GUID) -> i32,
    get_resolution: unsafe extern "system" fn(*mut c_void, *mut f64, *mut f64) -> i32,
    copy_palette: *const c_void,
    copy_pixels: unsafe extern "system" fn(*mut c_void, *const c_void, u32, u32, *mut u8) -> i32,
}

#[repr(C)]
struct IWICBitmapFrameDecode {
    vtbl: *const IWICBitmapSourceVtbl,
}

#[repr(C)]
struct IWICFormatConverterVtbl {
    base: IWICBitmapSourceVtbl,
    initialize: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const GUID,
        u32,
        *mut c_void,
        f64,
        u32,
    ) -> i32,
    can_convert: *const c_void,
}

#[repr(C)]
struct IWICFormatConverter {
    vtbl: *const IWICFormatConverterVtbl,
}

#[repr(C)]
struct IWICStream {
    vtbl: *const IWICStreamVtbl,
}

#[repr(C)]
struct IWICStreamVtbl {
    // IUnknown (0..2) + ISequentialStream (3..4) + IStream (5..13) = 14 slots
    base: [*const c_void; 14],
    initialize_from_istream: *const c_void,
    initialize_from_filename: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32,
}

#[repr(C)]
struct IWICBitmapEncoder {
    vtbl: *const IWICBitmapEncoderVtbl,
}

#[repr(C)]
struct IWICBitmapEncoderVtbl {
    base: IUnknownVtbl,
    initialize: unsafe extern "system" fn(*mut c_void, *mut c_void, u32) -> i32,
    get_container_format: *const c_void,
    get_encoder_info: *const c_void,
    set_color_contexts: *const c_void,
    set_palette: *const c_void,
    set_thumbnail: *const c_void,
    set_preview: *const c_void,
    create_new_frame: unsafe extern "system" fn(
        *mut c_void,
        *mut *mut IWICBitmapFrameEncode,
        *mut *mut c_void,
    ) -> i32,
    commit: unsafe extern "system" fn(*mut c_void) -> i32,
}

#[repr(C)]
struct IWICBitmapFrameEncode {
    vtbl: *const IWICBitmapFrameEncodeVtbl,
}

#[repr(C)]
struct IWICBitmapFrameEncodeVtbl {
    base: IUnknownVtbl,
    initialize: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    set_size: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32,
    set_resolution: *const c_void,
    set_pixel_format: unsafe extern "system" fn(*mut c_void, *mut GUID) -> i32,
    set_color_contexts: *const c_void,
    set_palette: *const c_void,
    set_thumbnail: *const c_void,
    write_pixels: unsafe extern "system" fn(*mut c_void, u32, u32, u32, *const u8) -> i32,
    write_source: *const c_void,
    commit: unsafe extern "system" fn(*mut c_void) -> i32,
}

#[repr(C)]
struct PropBag2 {
    dw_type: u32,
    vt: u16,
    cf_type: u16,
    dw_hint: u32,
    pstr_name: *mut u16,
    clsid: GUID,
}

#[repr(C)]
struct Variant {
    vt: u16,
    reserved1: u16,
    reserved2: u16,
    reserved3: u16,
    data: [u64; 2],
}

#[repr(C)]
struct IPropertyBag2Vtbl {
    base: IUnknownVtbl,
    read: *const c_void,
    write: unsafe extern "system" fn(*mut c_void, u32, *const PropBag2, *const Variant) -> i32,
}

#[repr(C)]
struct IPropertyBag2 {
    vtbl: *const IPropertyBag2Vtbl,
}

const VT_R4: u16 = 4;
const VT_BOOL: u16 = 11;

struct ComPtr<T> {
    ptr: *mut T,
}

impl<T> ComPtr<T> {
    fn new(ptr: *mut T) -> Option<Self> {
        (!ptr.is_null()).then_some(Self { ptr })
    }
    fn as_ptr(&self) -> *mut T {
        self.ptr
    }
}

impl<T> Drop for ComPtr<T> {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: every COM interface layout starts with an IUnknownVtbl pointer.
            unsafe {
                let vtbl = *(self.ptr as *const *const IUnknownVtbl);
                ((*vtbl).release)(self.ptr.cast());
            }
        }
    }
}

struct ComGuard {
    uninit: bool,
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.uninit {
            // SAFETY: paired with successful CoInitializeEx on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn hr_err(stage: &'static str, hr: i32) -> io::Error {
    io::Error::other(format!("WIC {stage} failed (HRESULT 0x{:08x})", hr as u32))
}

#[inline]
fn linear_to_srgb(v: f32) -> f32 {
    let x = v.clamp(0.0, 1.0);
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// Filmic HDR-to-SDR tone map for Windows scRGB linear float JXR screenshots
/// (SDR paper white ~ 1.0, HDR specular highlights up to ~ 12.0).
#[inline]
fn tonemap_scrgb_to_srgb_u8(v: f32) -> u8 {
    let x = if v.is_finite() { v.max(0.0) } else { 0.0 };
    // Smooth extended-Reinhard curve preserving SDR midtones while gently rolling off HDR peaks.
    let white = 4.0_f32;
    let mapped = (x * (1.0 + x / (white * white))) / (1.0 + x);
    (linear_to_srgb(mapped) * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Decoded RGBA8 image produced by Windows Imaging Component (WIC).
#[derive(Clone, Debug)]
pub struct WicDecodedImage {
    pub width: u32,
    pub height: u32,
    /// Tightly packed top-down `RGBA8` bytes (`width * height * 4`).
    pub rgba: Vec<u8>,
    pub is_hdr: bool,
}

/// Decode an image file on Windows via built-in WIC codecs (supports `.jxr`, `.wdp`, `.hdp`,
/// including Windows HDR Game Bar screenshots, plus OS-installed HEIF/AVIF/RAW/etc. codecs).
pub fn decode_wic_image_rgba(path: &Path) -> io::Result<WicDecodedImage> {
    if !path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("Image file not found: {}", path.display()),
        ));
    }
    // SAFETY: initializes COM apartment for the current thread; ComGuard cleans up only when S_OK/S_FALSE.
    let init_hr = unsafe { CoInitializeEx(null(), COINIT_MULTITHREADED as u32) };
    if init_hr < 0 && init_hr != RPC_E_CHANGED_MODE {
        return Err(hr_err("CoInitializeEx", init_hr));
    }
    let _com_guard = ComGuard {
        uninit: init_hr >= 0,
    };

    let mut factory_raw: *mut c_void = null_mut();
    // SAFETY: standard Windows WIC CLSID/IID.
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_WIC_IMAGING_FACTORY,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IWIC_IMAGING_FACTORY,
            &mut factory_raw,
        )
    };
    if hr < 0 {
        return Err(hr_err("CoCreateInstance(WICImagingFactory)", hr));
    }
    let factory = ComPtr::new(factory_raw.cast::<IWICImagingFactory>())
        .ok_or_else(|| io::Error::other("WIC null IWICImagingFactory"))?;

    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut decoder_raw: *mut IWICBitmapDecoder = null_mut();
    // SAFETY: factory is valid, wide_path is NUL-terminated UTF-16.
    let hr = unsafe {
        ((*(*factory.as_ptr()).vtbl).create_decoder_from_filename)(
            factory.as_ptr().cast(),
            wide_path.as_ptr(),
            null(),
            GENERIC_READ,
            WIC_DECODE_METADATA_CACHE_ON_DEMAND,
            &mut decoder_raw,
        )
    };
    if hr < 0 {
        return Err(hr_err("CreateDecoderFromFilename", hr));
    }
    let decoder =
        ComPtr::new(decoder_raw).ok_or_else(|| io::Error::other("WIC null IWICBitmapDecoder"))?;

    let mut frame_raw: *mut IWICBitmapFrameDecode = null_mut();
    // SAFETY: decoder is valid; requesting frame 0.
    let hr = unsafe {
        ((*(*decoder.as_ptr()).vtbl).get_frame)(decoder.as_ptr().cast(), 0, &mut frame_raw)
    };
    if hr < 0 {
        return Err(hr_err("IWICBitmapDecoder::GetFrame(0)", hr));
    }
    let frame =
        ComPtr::new(frame_raw).ok_or_else(|| io::Error::other("WIC null IWICBitmapFrameDecode"))?;

    let (mut width, mut height) = (0u32, 0u32);
    // SAFETY: frame is a valid IWICBitmapFrameDecode (inherits IWICBitmapSource).
    let hr = unsafe {
        ((*(*frame.as_ptr()).vtbl).get_size)(frame.as_ptr().cast(), &mut width, &mut height)
    };
    if hr < 0 || width == 0 || height == 0 {
        return Err(hr_err("IWICBitmapSource::GetSize", hr));
    }
    if width > MAX_WIC_DIM
        || height > MAX_WIC_DIM
        || u64::from(width) * u64::from(height) > MAX_WIC_PIXELS
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Image dimensions {width}x{height} exceed safe WIC limit"),
        ));
    }

    let mut native_fmt = GUID {
        data1: 0,
        data2: 0,
        data3: 0,
        data4: [0; 8],
    };
    // SAFETY: frame is valid.
    let _ = unsafe {
        ((*(*frame.as_ptr()).vtbl).get_pixel_format)(frame.as_ptr().cast(), &mut native_fmt)
    };
    let is_hdr = is_hdr_wic_format(&native_fmt);

    let mut converter_raw: *mut IWICFormatConverter = null_mut();
    // SAFETY: factory is valid.
    let hr = unsafe {
        ((*(*factory.as_ptr()).vtbl).create_format_converter)(
            factory.as_ptr().cast(),
            &mut converter_raw,
        )
    };
    if hr < 0 {
        return Err(hr_err("CreateFormatConverter", hr));
    }
    let converter = ComPtr::new(converter_raw)
        .ok_or_else(|| io::Error::other("WIC null IWICFormatConverter"))?;

    if is_hdr {
        // SAFETY: convert HDR scRGB/half-float frame to 128bpp linear RGBA float so we can
        // apply smooth filmic HDR->SDR tone mapping instead of hard-clipping highlights.
        let hr = unsafe {
            ((*(*converter.as_ptr()).vtbl).initialize)(
                converter.as_ptr().cast(),
                frame.as_ptr().cast(),
                &GUID_WIC_PIXEL_FORMAT_128BPP_RGBA_FLOAT,
                WIC_BITMAP_DITHER_NONE,
                null_mut(),
                0.0,
                WIC_BITMAP_PALETTE_CUSTOM,
            )
        };
        if hr >= 0 {
            let stride = width
                .checked_mul(16)
                .ok_or_else(|| io::Error::other("WIC HDR stride overflow"))?;
            let byte_len = stride
                .checked_mul(height)
                .ok_or_else(|| io::Error::other("WIC HDR buffer overflow"))?;
            let mut float_bytes = vec![0u8; byte_len as usize];
            // SAFETY: float_bytes has exact size `stride * height`.
            let copy_hr = unsafe {
                ((*(*converter.as_ptr()).vtbl).base.copy_pixels)(
                    converter.as_ptr().cast(),
                    null(),
                    stride,
                    byte_len,
                    float_bytes.as_mut_ptr(),
                )
            };
            if copy_hr >= 0 {
                let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
                for px in float_bytes.as_chunks::<16>().0 {
                    let r = f32::from_le_bytes([px[0], px[1], px[2], px[3]]);
                    let g = f32::from_le_bytes([px[4], px[5], px[6], px[7]]);
                    let b = f32::from_le_bytes([px[8], px[9], px[10], px[11]]);
                    let a = f32::from_le_bytes([px[12], px[13], px[14], px[15]]);
                    rgba.push(tonemap_scrgb_to_srgb_u8(r));
                    rgba.push(tonemap_scrgb_to_srgb_u8(g));
                    rgba.push(tonemap_scrgb_to_srgb_u8(b));
                    let au8 = if a.is_finite() {
                        (a.clamp(0.0, 1.0) * 255.0).round() as u8
                    } else {
                        255
                    };
                    rgba.push(au8);
                }
                return Ok(WicDecodedImage {
                    width,
                    height,
                    rgba,
                    is_hdr: true,
                });
            }
        }
    }

    // Standard SDR path (or fallback if HDR float conversion is unavailable): 32bpp RGBA8.
    // SAFETY: converter and frame are live COM objects.
    let hr = unsafe {
        ((*(*converter.as_ptr()).vtbl).initialize)(
            converter.as_ptr().cast(),
            frame.as_ptr().cast(),
            &GUID_WIC_PIXEL_FORMAT_32BPP_RGBA,
            WIC_BITMAP_DITHER_NONE,
            null_mut(),
            0.0,
            WIC_BITMAP_PALETTE_CUSTOM,
        )
    };
    if hr < 0 {
        return Err(hr_err("IWICFormatConverter::Initialize(32bppRGBA)", hr));
    }

    let stride = width
        .checked_mul(4)
        .ok_or_else(|| io::Error::other("WIC stride overflow"))?;
    let byte_len = stride
        .checked_mul(height)
        .ok_or_else(|| io::Error::other("WIC buffer overflow"))?;
    let mut rgba = vec![0u8; byte_len as usize];
    // SAFETY: rgba has exact length `stride * height`.
    let hr = unsafe {
        ((*(*converter.as_ptr()).vtbl).base.copy_pixels)(
            converter.as_ptr().cast(),
            null(),
            stride,
            byte_len,
            rgba.as_mut_ptr(),
        )
    };
    if hr < 0 {
        return Err(hr_err("IWICBitmapSource::CopyPixels", hr));
    }

    Ok(WicDecodedImage {
        width,
        height,
        rgba,
        is_hdr: false,
    })
}

/// Encode tightly packed `RGBA8` pixels into a JPEG XR (`.jxr` / Windows Media Photo) file
/// using Windows built-in WIC (`GUID_CONTAINER_FORMAT_WMP`).
/// `quality` is `1..=100` (`100` enables lossless JXR mode; `1..=99` sets WIC `ImageQuality`).
pub fn encode_wic_jxr_rgba(
    path: &Path,
    width: u32,
    height: u32,
    rgba: &[u8],
    quality: u8,
) -> io::Result<()> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| io::Error::other("WIC JXR dimensions overflow"))?;
    if width == 0 || height == 0 || rgba.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid RGBA buffer dimensions for JXR encoding",
        ));
    }

    // SAFETY: initializes COM on the current worker thread; ComGuard uninitializes on drop.
    let init_hr = unsafe { CoInitializeEx(null(), COINIT_MULTITHREADED as u32) };
    let uninit = init_hr >= 0;
    if init_hr < 0 && init_hr != RPC_E_CHANGED_MODE {
        return Err(hr_err("CoInitializeEx", init_hr));
    }
    let _com_guard = ComGuard { uninit };

    let mut factory_raw: *mut c_void = null_mut();
    // SAFETY: standard Windows WIC CLSID/IID.
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_WIC_IMAGING_FACTORY,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IWIC_IMAGING_FACTORY,
            &mut factory_raw,
        )
    };
    if hr < 0 {
        return Err(hr_err("CoCreateInstance(WICImagingFactory)", hr));
    }
    let factory = ComPtr::new(factory_raw.cast::<IWICImagingFactory>())
        .ok_or_else(|| io::Error::other("WIC factory pointer is null"))?;

    let mut stream_raw: *mut IWICStream = null_mut();
    // SAFETY: factory is a live IWICImagingFactory.
    let hr = unsafe {
        ((*(*factory.as_ptr()).vtbl).create_stream)(factory.as_ptr().cast(), &mut stream_raw)
    };
    if hr < 0 {
        return Err(hr_err("IWICImagingFactory::CreateStream", hr));
    }
    let stream =
        ComPtr::new(stream_raw).ok_or_else(|| io::Error::other("WIC stream pointer is null"))?;

    let wide: Vec<u16> = dunce::simplified(path)
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: stream is live and wide is NUL-terminated UTF-16.
    let hr = unsafe {
        ((*(*stream.as_ptr()).vtbl).initialize_from_filename)(
            stream.as_ptr().cast(),
            wide.as_ptr(),
            GENERIC_WRITE,
        )
    };
    if hr < 0 {
        return Err(hr_err("IWICStream::InitializeFromFilename", hr));
    }

    let mut encoder_raw: *mut IWICBitmapEncoder = null_mut();
    // SAFETY: factory is valid; requesting built-in Windows Media Photo (JXR) encoder.
    let hr = unsafe {
        ((*(*factory.as_ptr()).vtbl).create_encoder)(
            factory.as_ptr().cast(),
            &GUID_CONTAINER_FORMAT_WMP,
            null(),
            &mut encoder_raw,
        )
    };
    if hr < 0 {
        return Err(hr_err("CreateEncoder(WMP/JXR)", hr));
    }
    let encoder =
        ComPtr::new(encoder_raw).ok_or_else(|| io::Error::other("WIC encoder pointer is null"))?;

    // SAFETY: encoder and stream are live COM objects.
    let hr = unsafe {
        ((*(*encoder.as_ptr()).vtbl).initialize)(
            encoder.as_ptr().cast(),
            stream.as_ptr().cast(),
            WIC_BITMAP_ENCODER_NO_CACHE,
        )
    };
    if hr < 0 {
        return Err(hr_err("IWICBitmapEncoder::Initialize", hr));
    }

    let mut frame_raw: *mut IWICBitmapFrameEncode = null_mut();
    let mut bag_raw: *mut c_void = null_mut();
    // SAFETY: encoder is initialized; bag_raw receives an IPropertyBag2 for encoder options.
    let hr = unsafe {
        ((*(*encoder.as_ptr()).vtbl).create_new_frame)(
            encoder.as_ptr().cast(),
            &mut frame_raw,
            &mut bag_raw,
        )
    };
    if hr < 0 {
        return Err(hr_err("IWICBitmapEncoder::CreateNewFrame", hr));
    }
    let frame = ComPtr::new(frame_raw)
        .ok_or_else(|| io::Error::other("WIC frame encode pointer is null"))?;
    let bag = ComPtr::new(bag_raw.cast::<IPropertyBag2>());

    if let Some(ref prop_bag) = bag {
        if quality >= 100 {
            let mut prop_name: Vec<u16> = "Lossless"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let pb = PropBag2 {
                dw_type: 0,
                vt: 0,
                cf_type: 0,
                dw_hint: 0,
                pstr_name: prop_name.as_mut_ptr(),
                clsid: GUID::from_u128(0),
            };
            let mut val = Variant {
                vt: VT_BOOL,
                reserved1: 0,
                reserved2: 0,
                reserved3: 0,
                data: [0; 2],
            };
            // VARIANT_TRUE is -1i16 (0xFFFF) in the low 16 bits of the VARIANT union.
            val.data[0] = 0xFFFF;
            // SAFETY: prop_bag is a valid IPropertyBag2, prop_name is NUL-terminated UTF-16.
            let _ = unsafe {
                ((*(*prop_bag.as_ptr()).vtbl).write)(prop_bag.as_ptr().cast(), 1, &pb, &val)
            };
        } else {
            let mut prop_name: Vec<u16> = "ImageQuality"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let pb = PropBag2 {
                dw_type: 0,
                vt: 0,
                cf_type: 0,
                dw_hint: 0,
                pstr_name: prop_name.as_mut_ptr(),
                clsid: GUID::from_u128(0),
            };
            let q = (f32::from(quality.clamp(1, 99)) / 100.0).clamp(0.01, 0.99);
            let mut val = Variant {
                vt: VT_R4,
                reserved1: 0,
                reserved2: 0,
                reserved3: 0,
                data: [0; 2],
            };
            val.data[0] = u64::from(q.to_bits());
            // SAFETY: prop_bag is a valid IPropertyBag2, prop_name is NUL-terminated UTF-16.
            let _ = unsafe {
                ((*(*prop_bag.as_ptr()).vtbl).write)(prop_bag.as_ptr().cast(), 1, &pb, &val)
            };
        }
    }

    // SAFETY: frame is valid; passing the configured IPropertyBag2 (or null if unavailable).
    let hr = unsafe {
        ((*(*frame.as_ptr()).vtbl).initialize)(
            frame.as_ptr().cast(),
            bag.as_ref().map_or(null_mut(), |b| b.as_ptr().cast()),
        )
    };
    if hr < 0 {
        return Err(hr_err("IWICBitmapFrameEncode::Initialize", hr));
    }

    // SAFETY: frame is initialized.
    let hr = unsafe { ((*(*frame.as_ptr()).vtbl).set_size)(frame.as_ptr().cast(), width, height) };
    if hr < 0 {
        return Err(hr_err("IWICBitmapFrameEncode::SetSize", hr));
    }

    let has_alpha = rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
    let mut fmt = if has_alpha {
        GUID_WIC_PIXEL_FORMAT_32BPP_BGRA
    } else {
        GUID_WIC_PIXEL_FORMAT_24BPP_BGR
    };
    // SAFETY: fmt is an in/out GUID negotiated with the JXR encoder.
    let hr =
        unsafe { ((*(*frame.as_ptr()).vtbl).set_pixel_format)(frame.as_ptr().cast(), &mut fmt) };
    if hr < 0 {
        return Err(hr_err("IWICBitmapFrameEncode::SetPixelFormat", hr));
    }

    let (stride, upload) = if guid_eq(&fmt, &GUID_WIC_PIXEL_FORMAT_24BPP_BGR) {
        let s = width
            .checked_mul(3)
            .ok_or_else(|| io::Error::other("WIC stride overflow"))?;
        let mut buf = Vec::with_capacity((s as usize) * (height as usize));
        for px in rgba.as_chunks::<4>().0 {
            buf.push(px[2]);
            buf.push(px[1]);
            buf.push(px[0]);
        }
        (s, buf)
    } else if guid_eq(&fmt, &GUID_WIC_PIXEL_FORMAT_32BPP_RGBA) {
        let s = width
            .checked_mul(4)
            .ok_or_else(|| io::Error::other("WIC stride overflow"))?;
        (s, rgba.to_vec())
    } else {
        let s = width
            .checked_mul(4)
            .ok_or_else(|| io::Error::other("WIC stride overflow"))?;
        let mut buf = rgba.to_vec();
        for px in buf.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        (s, buf)
    };

    // SAFETY: upload holds `height * stride` bytes matching the negotiated pixel format.
    let hr = unsafe {
        ((*(*frame.as_ptr()).vtbl).write_pixels)(
            frame.as_ptr().cast(),
            height,
            stride,
            upload.len() as u32,
            upload.as_ptr(),
        )
    };
    if hr < 0 {
        return Err(hr_err("IWICBitmapFrameEncode::WritePixels", hr));
    }
    // SAFETY: frame is valid.
    let hr = unsafe { ((*(*frame.as_ptr()).vtbl).commit)(frame.as_ptr().cast()) };
    if hr < 0 {
        return Err(hr_err("IWICBitmapFrameEncode::Commit", hr));
    }
    // SAFETY: encoder is valid.
    let hr = unsafe { ((*(*encoder.as_ptr()).vtbl).commit)(encoder.as_ptr().cast()) };
    if hr < 0 {
        return Err(hr_err("IWICBitmapEncoder::Commit", hr));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wic_decodes_real_jxr_image_roundtrip() {
        let dir = std::env::temp_dir().join(format!("ffcraft-wic-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let jxr_hi = dir.join("sample_hi.jxr");
        let jxr_lo = dir.join("sample_lo.jxr");
        let w = 64u32;
        let h = 64u32;
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let r = ((x * 4 + y * 2) % 256) as u8;
                let g = ((y * 4 + (x ^ y) * 3) % 256) as u8;
                let b = (255u32.saturating_sub(x * 3)) as u8;
                pixels.extend_from_slice(&[r, g, b, 255]);
            }
        }
        encode_wic_jxr_rgba(&jxr_hi, w, h, &pixels, 95).expect("WIC should write high-q .jxr");
        encode_wic_jxr_rgba(&jxr_lo, w, h, &pixels, 25).expect("WIC should write low-q .jxr");
        let hi_bytes = std::fs::metadata(&jxr_hi).unwrap().len();
        let lo_bytes = std::fs::metadata(&jxr_lo).unwrap().len();
        assert!(
            lo_bytes < hi_bytes,
            "expected lower ImageQuality to produce smaller JXR ({lo_bytes} vs {hi_bytes})"
        );
        let decoded = decode_wic_image_rgba(&jxr_hi).expect("WIC should decode real .jxr");
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(decoded.width, w);
        assert_eq!(decoded.height, h);
        assert_eq!(decoded.rgba.len(), (w * h * 4) as usize);
        let mid = (((h / 2) * w + (w / 2)) * 4) as usize;
        assert!(
            (i32::from(decoded.rgba[mid]) - i32::from(pixels[mid])).abs() < 16,
            "red channel mismatch: got {}, expected {}",
            decoded.rgba[mid],
            pixels[mid]
        );
    }
}
