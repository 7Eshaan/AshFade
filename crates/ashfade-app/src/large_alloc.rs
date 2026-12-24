//! macOS can retain hundreds of MiB of empty large malloc blocks after a 4K
//! edit. Give large Rust buffers private anonymous mappings instead. Dropping
//! the last owner returns their pages even while the tray process stays alive.
//! This covers image and GPUI buffer types that own ordinary Vec allocations.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr;

const THRESHOLD: usize = 4 * 1024 * 1024;

#[global_allocator]
static ALLOCATOR: DesktopAllocator = DesktopAllocator;

struct DesktopAllocator;

fn mapped(layout: Layout) -> bool {
    // mmap is page-aligned (at least 4 KiB on Intel and Apple Silicon).
    layout.size() >= THRESHOLD && layout.align() <= 4096
}

// SAFETY: Allocation and deallocation choose the same backend solely from
// the supplied layout. Mappings never go to System, even on allocation error.
// The default realloc handles transitions across the threshold.
unsafe impl GlobalAlloc for DesktopAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !mapped(layout) {
            // SAFETY: Forward the caller's valid layout unchanged.
            return unsafe { System.alloc(layout) };
        }
        // SAFETY: No fixed address or file descriptor. A successful mapping
        // is private, writable and large enough for the non-zero layout.
        let address = unsafe {
            libc::mmap(
                ptr::null_mut(),
                layout.size(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_ANON | libc::MAP_PRIVATE,
                -1,
                0,
            )
        };
        if address == libc::MAP_FAILED {
            ptr::null_mut()
        } else {
            address.cast()
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if mapped(layout) {
            // SAFETY: New anonymous mappings are zero-initialized by the OS.
            unsafe { self.alloc(layout) }
        } else {
            // SAFETY: Same layout contract as alloc.
            unsafe { System.alloc_zeroed(layout) }
        }
    }

    unsafe fn dealloc(&self, address: *mut u8, layout: Layout) {
        if mapped(layout) {
            // Preserve thread-local `errno` across `munmap` when dropping large Vecs on error paths.
            let saved_errno = unsafe { *libc::__error() };
            // SAFETY: The caller relinquishes the original mapping with its
            // original length. Darwin rounds the end up to the page boundary.
            unsafe { libc::munmap(address.cast(), layout.size()) };
            unsafe { *libc::__error() = saved_errno };
        } else {
            // SAFETY: All non-mapped allocations originate in System.
            unsafe { System.dealloc(address, layout) };
        }
    }

    unsafe fn realloc(&self, address: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let Ok(new_layout) = Layout::from_size_align(new_size, layout.align()) else {
            return ptr::null_mut();
        };
        if !mapped(layout) && !mapped(new_layout) {
            // Preserve native in-place `System.realloc` growth for all normal (< 4 MiB) allocations.
            // SAFETY: Both old and new layouts belong to `System`.
            return unsafe { System.realloc(address, layout, new_size) };
        }
        // Transitioning across or within mapped regions uses alloc + copy + dealloc.
        // SAFETY: Matches `GlobalAlloc::realloc` default contract.
        let new_ptr = unsafe { self.alloc(new_layout) };
        if !new_ptr.is_null() {
            unsafe {
                ptr::copy_nonoverlapping(address, new_ptr, layout.size().min(new_size));
                self.dealloc(address, layout);
            }
        }
        new_ptr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_buffers_remain_zeroed_and_preserve_data_across_resizes() {
        assert!(!mapped(Layout::from_size_align(THRESHOLD, 8192).unwrap()));
        assert!(mapped(Layout::from_size_align(THRESHOLD, 4096).unwrap()));
        let mut bytes = vec![0u8; THRESHOLD + 7];
        assert!(bytes.iter().all(|&byte| byte == 0));
        bytes[7] = 42;
        bytes.truncate(16);
        bytes.shrink_to_fit();
        assert_eq!(bytes[7], 42);
        bytes.resize(THRESHOLD + 1, 5);
        assert_eq!((bytes[7], bytes[THRESHOLD]), (42, 5));
    }
}
