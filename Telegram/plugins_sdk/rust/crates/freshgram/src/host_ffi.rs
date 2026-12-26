#![expect(
    unsafe_code,
    reason = "WASM host import and linear-memory ABI boundary"
)]

use std::{ptr, slice};

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "freshgram")]
unsafe extern "C" {
    #[link_name = "call"]
    fn raw_host_call(
        request: *const u8,
        length: u32,
        response: *mut u32,
        response_length: *mut u32,
    ) -> i32;
}

#[cfg(not(target_arch = "wasm32"))]
fn raw_host_call(
    _request: *const u8,
    _length: u32,
    _response: *mut u32,
    _response_length: *mut u32,
) -> i32 {
    -1
}

fn rounded(size: u32) -> usize {
    size.max(1) as usize
}

/// Allocates a guest linear-memory buffer for the host to write CBOR bytes into.
#[must_use]
pub fn alloc(size: u32) -> u32 {
    let buffer = vec![0u8; rounded(size)].into_boxed_slice();
    Box::into_raw(buffer) as *mut u8 as usize as u32
}

/// Frees a buffer previously allocated by [`alloc`].
pub fn free(pointer: u32, size: u32) {
    if pointer == 0 {
        return;
    }
    let slice_ptr = ptr::slice_from_raw_parts_mut(pointer as usize as *mut u8, rounded(size));
    // SAFETY: `pointer` and `size` match the boxed slice leaked by `alloc`.
    drop(unsafe { Box::from_raw(slice_ptr) });
}

/// Copies a CBOR payload passed from the host into an owned byte vector.
#[must_use]
pub fn copy_guest_bytes(pointer: u32, size: u32) -> Vec<u8> {
    if pointer == 0 || size == 0 {
        return Vec::new();
    }
    // SAFETY: The host guarantees `[pointer, pointer + size)` is valid linear memory
    // allocated via `fg_alloc` for the duration of the entrypoint call.
    let bytes = unsafe { slice::from_raw_parts(pointer as usize as *const u8, size as usize) };
    bytes.to_vec()
}

/// Sends an encoded CBOR request to the `freshgram::call` host import.
pub(crate) fn host_call(request: &[u8]) -> Result<Vec<u8>, i32> {
    let Ok(len) = u32::try_from(request.len()) else {
        return Err(-2);
    };
    let mut response_ptr = 0u32;
    let mut response_len = 0u32;
    #[cfg(target_arch = "wasm32")]
    // SAFETY: `request` is a valid byte slice and the output pointers are valid stack locals.
    let status =
        unsafe { raw_host_call(request.as_ptr(), len, &mut response_ptr, &mut response_len) };
    #[cfg(not(target_arch = "wasm32"))]
    let status = raw_host_call(request.as_ptr(), len, &mut response_ptr, &mut response_len);

    if status != 0 || response_ptr == 0 {
        return Err(status);
    }
    let bytes = copy_guest_bytes(response_ptr, response_len);
    free(response_ptr, response_len);
    Ok(bytes)
}
