//! Raw CoreFoundation/IOKit declarations used by battery status and GPU-name
//! lookups. Kept isolated in its own file since it's the largest unsafe
//! surface in the codebase — safe wrapper functions live in `super` (i.e.
//! `platform::macos`), nothing outside this file touches these signatures
//! directly.
#![allow(non_camel_case_types, non_upper_case_globals, dead_code)]

use std::ffi::c_void;
use std::os::raw::{c_char, c_int, c_long, c_uchar};

pub type CFIndex = c_long;
pub type CFTypeRef = *const c_void;
pub type CFStringRef = *const c_void;
pub type CFDictionaryRef = *const c_void;
pub type CFArrayRef = *const c_void;
pub type CFAllocatorRef = *const c_void;
pub type CFNumberRef = *const c_void;
pub type CFNumberType = c_int;
pub type Boolean = c_uchar;
pub type CFStringEncoding = u32;
pub type CFTypeID = std::os::raw::c_ulong;
pub type CFDataRef = *const c_void;
pub type CFMutableDictionaryRef = *mut c_void;

pub type kern_return_t = c_int;
pub type mach_port_t = std::os::raw::c_uint;
pub type io_object_t = mach_port_t;
pub type io_iterator_t = io_object_t;
pub type io_registry_entry_t = io_object_t;
pub type IOOptionBits = u32;

pub const K_CF_STRING_ENCODING_UTF8: CFStringEncoding = 0x0800_0100;
pub const K_CF_NUMBER_SINT32_TYPE: CFNumberType = 3;
/// `kIOMainPortDefault` (formerly `kIOMasterPortDefault`) is `MACH_PORT_NULL`.
pub const K_IO_MAIN_PORT_DEFAULT: mach_port_t = 0;
pub const KERN_SUCCESS: kern_return_t = 0;
pub const K_IO_SERVICE_PLANE: &std::ffi::CStr = c"IOService";

unsafe extern "C" {
    pub static kCFAllocatorDefault: CFAllocatorRef;

    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
    pub fn CFNumberGetTypeID() -> CFTypeID;
    pub fn CFBooleanGetTypeID() -> CFTypeID;
    pub fn CFArrayGetCount(array: CFArrayRef) -> CFIndex;
    pub fn CFArrayGetValueAtIndex(array: CFArrayRef, idx: CFIndex) -> *const c_void;
    pub fn CFStringCreateWithCString(
        alloc: CFAllocatorRef,
        c_str: *const c_char,
        encoding: CFStringEncoding,
    ) -> CFStringRef;
    pub fn CFDictionaryGetValue(dict: CFDictionaryRef, key: *const c_void) -> *const c_void;
    pub fn CFNumberGetValue(number: CFNumberRef, the_type: CFNumberType, value_ptr: *mut c_void) -> Boolean;
    pub fn CFBooleanGetValue(boolean: *const c_void) -> Boolean;
    pub fn CFStringGetTypeID() -> CFTypeID;
    pub fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: CFIndex,
        encoding: CFStringEncoding,
    ) -> Boolean;
    pub fn CFDataGetTypeID() -> CFTypeID;
    pub fn CFDataGetLength(data: CFDataRef) -> CFIndex;
    pub fn CFDataGetBytePtr(data: CFDataRef) -> *const u8;
}

unsafe extern "C" {
    /// Returns an opaque "blob" (owned — must `CFRelease`) describing the
    /// current power sources.
    pub fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    /// Returns the list of power sources in `blob` (owned — must
    /// `CFRelease`).
    pub fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFArrayRef;
    /// Returns the description dictionary for one power source. Per Apple's
    /// "Get" naming convention this is *not* owned by the caller — no
    /// release needed.
    pub fn IOPSGetPowerSourceDescription(blob: CFTypeRef, ps: CFTypeRef) -> CFDictionaryRef;
}

unsafe extern "C" {
    /// Returns a matching dictionary for `name` (an IOKit class). Ownership
    /// passes to `IOServiceGetMatchingServices`, which consumes it.
    pub fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    /// Consumes one reference to `matching`, whatever the result. On success
    /// `existing` holds an iterator the caller must `IOObjectRelease`.
    pub fn IOServiceGetMatchingServices(
        main_port: mach_port_t,
        matching: CFMutableDictionaryRef,
        existing: *mut io_iterator_t,
    ) -> kern_return_t;
    /// Next object from `iterator` (owned — must `IOObjectRelease`), or 0
    /// when exhausted.
    pub fn IOIteratorNext(iterator: io_iterator_t) -> io_object_t;
    pub fn IOObjectRelease(object: io_object_t) -> kern_return_t;
    /// Copies the property `key` of `entry` (owned — must `CFRelease`), or
    /// null if it has none.
    pub fn IORegistryEntryCreateCFProperty(
        entry: io_registry_entry_t,
        key: CFStringRef,
        allocator: CFAllocatorRef,
        options: IOOptionBits,
    ) -> CFTypeRef;
    /// On success `parent` holds the parent entry in `plane` (owned — must
    /// `IOObjectRelease`).
    pub fn IORegistryEntryGetParentEntry(
        entry: io_registry_entry_t,
        plane: *const c_char,
        parent: *mut io_registry_entry_t,
    ) -> kern_return_t;
}
