use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    slice, str,
};

use crate::{ImageForm, ImageLoadMode, ImageSize, Renderer};

const OK: i32 = 0;
const INVALID_ARGUMENT: i32 = 1;
const INVALID_UTF8: i32 = 2;
const OPERATION_FAILED: i32 = 3;
const PANIC: i32 = 4;

pub struct FfiRenderer(Renderer);

#[repr(C)]
pub struct AnanBuffer {
    pub data: *mut u8,
    pub len: usize,
}

unsafe fn utf8<'a>(data: *const u8, len: usize) -> Result<&'a str, i32> {
    if data.is_null() {
        return Err(INVALID_ARGUMENT);
    }
    // SAFETY: the caller supplies a valid UTF-8 byte range for this ABI call.
    unsafe { str::from_utf8(slice::from_raw_parts(data, len)) }.map_err(|_| INVALID_UTF8)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn anan_renderer_create(
    assets_dir: *const u8,
    assets_dir_len: usize,
    load_mode: u32,
    out_renderer: *mut *mut FfiRenderer,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if out_renderer.is_null() {
            return INVALID_ARGUMENT;
        }
        // SAFETY: validated non-null output pointer from the caller.
        unsafe { *out_renderer = std::ptr::null_mut() };
        let path = match unsafe { utf8(assets_dir, assets_dir_len) } {
            Ok(path) => path,
            Err(status) => return status,
        };
        let mode = match load_mode {
            0 => ImageLoadMode::Realtime,
            1 => ImageLoadMode::Preload,
            _ => return INVALID_ARGUMENT,
        };
        match Renderer::load(std::path::Path::new(path), mode) {
            Ok(renderer) => {
                // SAFETY: validated non-null output pointer from the caller.
                unsafe { *out_renderer = Box::into_raw(Box::new(FfiRenderer(renderer))) };
                OK
            }
            Err(_) => OPERATION_FAILED,
        }
    }));
    result.unwrap_or(PANIC)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn anan_renderer_render_png(
    renderer: *const FfiRenderer,
    word: *const u8,
    word_len: usize,
    emotion: *const u8,
    emotion_len: usize,
    form: u32,
    image_size: u32,
    font_size: u8,
    out_png: *mut AnanBuffer,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if renderer.is_null() || out_png.is_null() || font_size == 0 {
            return INVALID_ARGUMENT;
        }
        // SAFETY: validated non-null output pointer from the caller.
        unsafe {
            *out_png = AnanBuffer {
                data: std::ptr::null_mut(),
                len: 0,
            }
        };
        let word = match unsafe { utf8(word, word_len) } {
            Ok(value) if !value.is_empty() => value,
            Ok(_) => return INVALID_ARGUMENT,
            Err(status) => return status,
        };
        let emotion = match unsafe { utf8(emotion, emotion_len) } {
            Ok(value) => value,
            Err(status) => return status,
        };
        let form = match form {
            0 => ImageForm::Normal,
            1 => ImageForm::Super,
            _ => return INVALID_ARGUMENT,
        };
        let image_size = match image_size {
            0 => ImageSize::Smaller,
            1 => ImageSize::Original,
            _ => return INVALID_ARGUMENT,
        };
        if !crate::is_image_category(form, emotion) {
            return INVALID_ARGUMENT;
        }
        // SAFETY: renderer is non-null and remains owned by the caller for this call.
        match unsafe {
            (&*renderer)
                .0
                .render_png(word, emotion, form, image_size, font_size)
        } {
            Ok(png) => {
                let len = png.len();
                let data = Box::into_raw(png.into_boxed_slice()) as *mut u8;
                // SAFETY: validated non-null output pointer from the caller.
                unsafe { *out_png = AnanBuffer { data, len } };
                OK
            }
            Err(_) => OPERATION_FAILED,
        }
    }));
    result.unwrap_or(PANIC)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn anan_buffer_free(buffer: *mut AnanBuffer) {
    if buffer.is_null() {
        return;
    }
    // SAFETY: the buffer must have been returned by anan_renderer_render_png.
    let buffer = unsafe { &mut *buffer };
    if !buffer.data.is_null() {
        // SAFETY: data and len originate from Box<[u8]> in this DLL.
        unsafe {
            drop(Box::from_raw(slice::from_raw_parts_mut(
                buffer.data,
                buffer.len,
            )))
        };
    }
    buffer.data = std::ptr::null_mut();
    buffer.len = 0;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn anan_renderer_free(renderer: *mut FfiRenderer) {
    if !renderer.is_null() {
        // SAFETY: renderer must have been returned by anan_renderer_create.
        unsafe { drop(Box::from_raw(renderer)) };
    }
}
