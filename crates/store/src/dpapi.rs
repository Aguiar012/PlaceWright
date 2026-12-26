//! Windows' data protection (DPAPI) for the user running this program: bytes wrapped
//! here unwrap only for the same Windows account on the same machine.
//!
//! The two calls are `CryptProtectData` and `CryptUnprotectData` from `crypt32.dll`,
//! through `windows-sys`. Calling a foreign function is `unsafe`, which the workspace
//! denies; it is allowed in this module alone, and each block says why it is sound.
#![allow(unsafe_code)]

use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

/// What a blob is made for.
pub(crate) struct Purpose {
    /// Mixed into every wrap and needed to unwrap, so a blob made for this purpose is
    /// good for no other, and another program's blob is not taken for one of ours.
    entropy: &'static [u8],
    /// The description Windows keeps, unencrypted, in the blob.
    description: &'static str,
}

/// A guest's key.
pub(crate) const GUEST_KEY: Purpose = Purpose {
    entropy: b"placewright guest key 1",
    description: "PlaceWright guest key",
};

/// A login kept between runs.
pub(crate) const LOGIN: Purpose = Purpose {
    entropy: b"placewright login 1",
    description: "PlaceWright login",
};

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        // Windows only reads an input blob; the type is `*mut` for its output blobs.
        pbData: bytes.as_ptr().cast_mut(),
    }
}

/// Copies out a blob Windows allocated, wipes it if it held a secret, and frees it.
fn take(output: CRYPT_INTEGER_BLOB, secret: bool) -> Vec<u8> {
    if output.pbData.is_null() {
        return Vec::new();
    }
    let len = output.cbData as usize;
    // SAFETY: after a call that succeeded, Windows gives `cbData` bytes at `pbData`,
    // allocated with `LocalAlloc` and owned by the caller. They are read and wiped
    // here, then freed once with `LocalFree`, and never touched after.
    unsafe {
        let bytes = std::slice::from_raw_parts(output.pbData, len).to_vec();
        if secret {
            ptr::write_bytes(output.pbData, 0, len);
        }
        LocalFree(output.pbData.cast());
        bytes
    }
}

/// `data` wrapped for the current Windows user on this machine.
pub(crate) fn protect(purpose: &Purpose, data: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob(data);
    let entropy = blob(purpose.entropy);
    let description: Vec<u16> = purpose.description.encode_utf16().chain([0]).collect();
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    // SAFETY: every pointer is to a live local for the length of the call: the two
    // input blobs point into `data` and the purpose, the description ends with a nul,
    // and `output` is written by Windows. The reserved and prompt arguments may be
    // null, and `CRYPTPROTECT_UI_FORBIDDEN` keeps it from ever showing a dialog.
    let done = unsafe {
        CryptProtectData(
            &input,
            description.as_ptr(),
            &entropy,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(take(output, false))
}

/// The bytes inside a blob [`protect`] made, if this user on this machine made it and
/// it is whole.
pub(crate) fn unprotect(purpose: &Purpose, wrapped: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob(wrapped);
    let entropy = blob(purpose.entropy);
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    // SAFETY: as in `protect`. The description is not asked for, which a null
    // pointer says.
    let done = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            &entropy,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(take(output, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_and_unwraps_and_a_changed_blob_does_not() {
        let secret = [7u8; 32];
        let wrapped = protect(&GUEST_KEY, &secret).unwrap();
        assert!(!wrapped.windows(secret.len()).any(|run| run == secret));
        assert_eq!(unprotect(&GUEST_KEY, &wrapped).unwrap(), secret);
        assert!(unprotect(&LOGIN, &wrapped).is_err(), "for another purpose");
        let mut changed = wrapped.clone();
        let last = changed.len() - 1;
        changed[last] ^= 1;
        assert!(unprotect(&GUEST_KEY, &changed).is_err());
        assert!(unprotect(&GUEST_KEY, &[]).is_err());
    }
}
