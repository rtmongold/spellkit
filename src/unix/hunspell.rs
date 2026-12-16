use std::ffi::{CStr, CString, c_char};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use crate::unix::ffi::{
    Hunhandle, Hunspell_add, Hunspell_create, Hunspell_destroy, Hunspell_free_list,
    Hunspell_remove, Hunspell_spell, Hunspell_suggest,
};

/// The system Hunspell library.
#[derive(Debug)]
pub(super) struct Engine {
    hunspell: *mut Hunhandle,
}

impl Engine {
    pub(super) fn new(aff: &Path, dic: &Path) -> Result<Self, String> {
        let aff_c = CString::new(aff.as_os_str().as_bytes())
            .map_err(|_| "dictionary path contains NUL".to_owned())?;
        let dic_c = CString::new(dic.as_os_str().as_bytes())
            .map_err(|_| "dictionary path contains NUL".to_owned())?;
        let hunspell = unsafe { Hunspell_create(aff_c.as_ptr(), dic_c.as_ptr()) };
        if hunspell.is_null() {
            return Err("Hunspell_create returned null".into());
        }
        Ok(Engine { hunspell })
    }

    pub(super) fn spell(&self, word: &str) -> bool {
        // A word with a NUL can't reach Hunspell; it isn't reported.
        let Ok(cstr) = CString::new(word) else {
            return true;
        };
        unsafe { Hunspell_spell(self.hunspell, cstr.as_ptr()) != 0 }
    }

    pub(super) fn suggest(&self, word: &str, max: usize) -> Vec<String> {
        let Ok(cstr) = CString::new(word) else {
            return Vec::new();
        };

        unsafe {
            let mut list: *mut *mut c_char = ptr::null_mut();
            let n = Hunspell_suggest(self.hunspell, &mut list, cstr.as_ptr());
            if n <= 0 || list.is_null() {
                return Vec::new();
            }

            let mut out = Vec::new();
            let take = (n as usize).min(max);
            for i in 0..take {
                let p = *list.add(i);
                if p.is_null() {
                    continue;
                }
                if let Ok(s) = CStr::from_ptr(p).to_str() {
                    out.push(s.to_owned());
                }
            }
            Hunspell_free_list(self.hunspell, &mut list, n);
            out
        }
    }

    /// Words with a NUL are skipped.
    pub(super) fn add(&mut self, word: &str) {
        let Ok(cstr) = CString::new(word) else {
            return;
        };
        unsafe { Hunspell_add(self.hunspell, cstr.as_ptr()) };
    }

    /// Words with a NUL are skipped.
    pub(super) fn remove(&mut self, word: &str) {
        let Ok(cstr) = CString::new(word) else {
            return;
        };
        unsafe { Hunspell_remove(self.hunspell, cstr.as_ptr()) };
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            Hunspell_destroy(self.hunspell);
        }
    }
}
