//! macOS-specific system-info gathering (fields not covered by `sysinfo`).

mod iokit_ffi;

use std::ffi::{c_void, CString};
use std::sync::OnceLock;

/// 1-minute load average via `libc::getloadavg`.
pub fn load_avg() -> Option<f64> {
    let mut loads: [f64; 3] = [0.0; 3];
    // SAFETY: `loads` is a valid 3-element buffer for the call to write into;
    // `getloadavg` never writes past the count we pass.
    let got = unsafe { libc::getloadavg(loads.as_mut_ptr(), 3) };
    if got <= 0 {
        None
    } else {
        Some(loads[0])
    }
}

/// Not a macOS concept — `load_avg()` is the native metric here.
pub fn cpu_percent() -> Option<f32> {
    None
}

/// `vm.swapusage` reports `xsu_total`/`xsu_used` in bytes via a fixed-size
/// C struct with no `libc`-crate equivalent, so it's declared locally.
#[repr(C)]
struct XswUsage {
    xsu_total: u64,
    xsu_avail: u64,
    xsu_used: u64,
    xsu_pagesize: u32,
    xsu_encrypted: i32,
}

pub fn swap_info() -> Option<(u64, u64)> {
    let name = CString::new("vm.swapusage").ok()?;
    let mut usage = XswUsage { xsu_total: 0, xsu_avail: 0, xsu_used: 0, xsu_pagesize: 0, xsu_encrypted: 0 };
    let mut size = std::mem::size_of::<XswUsage>();
    // SAFETY: `usage`/`size` describe a valid, correctly-sized output buffer;
    // no new value is being set (newp/newlen are null/0).
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            &mut usage as *mut XswUsage as *mut c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    const MB: u64 = 1024 * 1024;
    Some((usage.xsu_used / MB, usage.xsu_total / MB))
}

pub fn local_time_string() -> Option<String> {
    // SAFETY: `time(null)` just reads the clock, no output pointer to
    // validate.
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `tm` is a valid, correctly-sized output struct; `localtime_r`
    // fully initializes it on success and we only read it after checking
    // the return value.
    let rc = unsafe { libc::localtime_r(&now, &mut tm) };
    if rc.is_null() {
        return None;
    }
    let offset_mins = tm.tm_gmtoff / 60;
    let sign = if offset_mins >= 0 { '+' } else { '-' };
    Some(format!(
        "{:02}:{:02}:{:02} (UTC{sign}{:02}:{:02})",
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
        (offset_mins.abs()) / 60,
        (offset_mins.abs()) % 60,
    ))
}

// --- Battery, via IOKit power sources ---

use iokit_ffi::*;

fn cf_string(s: &str) -> Option<CFStringRef> {
    let c = CString::new(s).ok()?;
    // SAFETY: `c` is a valid, NUL-terminated C string alive for this call;
    // CFStringCreateWithCString copies its contents into the returned
    // CFStringRef, which we own and must CFRelease.
    let cf = unsafe { CFStringCreateWithCString(kCFAllocatorDefault, c.as_ptr(), K_CF_STRING_ENCODING_UTF8) };
    if cf.is_null() { None } else { Some(cf) }
}

/// Look up an `i32` value stored under `key` in `dict`. Returns `None` if
/// the key is absent or its value isn't a CFNumber.
fn dict_get_i32(dict: CFDictionaryRef, key: &str) -> Option<i32> {
    let cf_key = cf_string(key)?;
    // SAFETY: `dict`/`cf_key` are both valid CF objects for the duration of
    // this call.
    let value = unsafe { CFDictionaryGetValue(dict, cf_key) };
    // SAFETY: `cf_key` was created above and is owned by us.
    unsafe { CFRelease(cf_key) };
    // SAFETY: `value` is a valid CF object when non-null; CFGetTypeID only
    // reads its type tag.
    if value.is_null() || unsafe { CFGetTypeID(value) != CFNumberGetTypeID() } {
        return None;
    }
    let mut out: i32 = 0;
    // SAFETY: `value` was just returned as non-null by CFDictionaryGetValue;
    // `out` is a valid i32 output slot matching K_CF_NUMBER_SINT32_TYPE.
    let ok = unsafe { CFNumberGetValue(value, K_CF_NUMBER_SINT32_TYPE, &mut out as *mut i32 as *mut c_void) };
    if ok != 0 { Some(out) } else { None }
}

fn dict_get_bool(dict: CFDictionaryRef, key: &str) -> Option<bool> {
    let cf_key = cf_string(key)?;
    // SAFETY: see `dict_get_i32`.
    let value = unsafe { CFDictionaryGetValue(dict, cf_key) };
    unsafe { CFRelease(cf_key) };
    // SAFETY: see the type check in `dict_get_i32`.
    if value.is_null() || unsafe { CFGetTypeID(value) != CFBooleanGetTypeID() } {
        return None;
    }
    // SAFETY: `value` is non-null and was just checked to be a CFBoolean.
    Some(unsafe { CFBooleanGetValue(value) } != 0)
}

pub fn battery() -> Option<(u8, bool)> {
    // SAFETY: no arguments; returns an owned CFTypeRef we must CFRelease.
    let blob = unsafe { IOPSCopyPowerSourcesInfo() };
    if blob.is_null() {
        return None;
    }
    // SAFETY: `blob` is a valid, non-null CFTypeRef from the call above,
    // alive for the duration of this function.
    let list = unsafe { IOPSCopyPowerSourcesList(blob) };
    if list.is_null() {
        unsafe { CFRelease(blob) };
        return None;
    }

    // SAFETY: `list` is a valid, non-null CFArrayRef.
    let count = unsafe { CFArrayGetCount(list) };
    let mut result = None;
    for i in 0..count {
        // SAFETY: `i` is within `[0, count)`, `list` is valid for this loop.
        let ps = unsafe { CFArrayGetValueAtIndex(list, i) };
        if ps.is_null() {
            continue;
        }
        // SAFETY: `blob`/`ps` are both valid CF objects; the returned
        // dictionary is not owned by us (Apple's "Get" convention).
        let desc = unsafe { IOPSGetPowerSourceDescription(blob, ps) };
        if desc.is_null() {
            continue;
        }
        let current = dict_get_i32(desc, "Current Capacity");
        let max = dict_get_i32(desc, "Max Capacity");
        if let (Some(current), Some(max)) = (current, max)
            && max > 0
        {
            let pct = ((current as f64 / max as f64) * 100.0).round().clamp(0.0, 100.0) as u8;
            let charging = dict_get_bool(desc, "Is Charging").unwrap_or(false);
            result = Some((pct, charging));
            break;
        }
    }

    // SAFETY: both are valid, owned CFTypeRefs obtained above.
    unsafe {
        CFRelease(list);
        CFRelease(blob);
    }
    result
}

// --- GPU name, via IOKit service registry ---

/// How many IOService-plane parents of an `IOAccelerator` to look through
/// for a `model`. Apple silicon's AGX accelerator carries it directly; on
/// Intel Macs it sits on the GPU's `IOPCIDevice` one or two levels up. The
/// bound keeps the walk from reaching the platform expert, whose `model` is
/// the Mac's model identifier (e.g. `Mac16,8`), not a GPU name.
const GPU_PARENT_DEPTH: usize = 3;

/// Reads the GPU name from the IORegistry (`model` of the first
/// `IOAccelerator`), which takes a few milliseconds. It used to come from
/// `system_profiler SPDisplaysDataType`, which costs 100-200 ms warm and
/// over a second when its frameworks aren't in the page cache, all of it
/// before the picker could draw its first frame.
pub fn gpu_name() -> Option<String> {
    static CACHE: OnceLock<Option<String>> = OnceLock::new();
    CACHE
        .get_or_init(|| gpu_name_from_ioregistry().map(|name| crate::sanitize::term_safe(&name).into_owned()))
        .clone()
}

fn gpu_name_from_ioregistry() -> Option<String> {
    // SAFETY: the class name is a valid C string; the returned dictionary is
    // consumed by IOServiceGetMatchingServices below.
    let matching = unsafe { IOServiceMatching(c"IOAccelerator".as_ptr()) };
    if matching.is_null() {
        return None;
    }
    let mut iter: io_iterator_t = 0;
    // SAFETY: `matching` is a valid dictionary (consumed by this call) and
    // `iter` a valid output slot.
    if unsafe { IOServiceGetMatchingServices(K_IO_MAIN_PORT_DEFAULT, matching, &mut iter) } != KERN_SUCCESS {
        return None;
    }
    let key = cf_string("model")?;
    let mut result = None;
    loop {
        // SAFETY: `iter` is the valid iterator obtained above.
        let service = unsafe { IOIteratorNext(iter) };
        if service == 0 {
            break;
        }
        result = model_of_entry_or_parents(service, key);
        // SAFETY: `service` is an owned object from IOIteratorNext.
        unsafe { IOObjectRelease(service) };
        if result.is_some() {
            break;
        }
    }
    // SAFETY: `key` and `iter` are owned objects created above.
    unsafe {
        CFRelease(key);
        IOObjectRelease(iter);
    }
    result
}

/// `model` of `entry`, or of its nearest IOService-plane parent within
/// [`GPU_PARENT_DEPTH`] levels. Does not take ownership of `entry`.
fn model_of_entry_or_parents(entry: io_registry_entry_t, key: CFStringRef) -> Option<String> {
    let mut current = entry;
    let mut owned = false; // `entry` belongs to the caller; parents are ours
    let mut result = None;
    for depth in 0..=GPU_PARENT_DEPTH {
        // SAFETY: `current` is a valid registry entry and `key` a valid
        // CFString; the returned property, if any, is owned by us.
        let value = unsafe { IORegistryEntryCreateCFProperty(current, key, kCFAllocatorDefault, 0) };
        if !value.is_null() {
            result = cf_to_string(value);
            // SAFETY: `value` is the owned property copied above.
            unsafe { CFRelease(value) };
        }
        if result.is_some() || depth == GPU_PARENT_DEPTH {
            break;
        }
        let mut parent: io_registry_entry_t = 0;
        // SAFETY: `current` is valid, the plane name a valid C string and
        // `parent` a valid output slot.
        let rc = unsafe { IORegistryEntryGetParentEntry(current, K_IO_SERVICE_PLANE.as_ptr(), &mut parent) };
        if owned {
            // SAFETY: `current` is a parent we obtained (and own) earlier.
            unsafe { IOObjectRelease(current) };
        }
        if rc != KERN_SUCCESS {
            return result;
        }
        current = parent;
        owned = true;
    }
    if owned {
        // SAFETY: as above.
        unsafe { IOObjectRelease(current) };
    }
    result
}

/// A `model` property is a CFString on Apple silicon and NUL-terminated
/// CFData on Intel GPUs.
fn cf_to_string(value: CFTypeRef) -> Option<String> {
    // SAFETY: `value` is a valid, non-null CF object; the type checks gate
    // which accessors are used on it.
    let type_id = unsafe { CFGetTypeID(value) };
    let text = if type_id == unsafe { CFStringGetTypeID() } {
        let mut buf = [0 as std::os::raw::c_char; 256];
        // SAFETY: `buf` is a writable buffer of the size passed.
        let ok = unsafe { CFStringGetCString(value, buf.as_mut_ptr(), buf.len() as CFIndex, K_CF_STRING_ENCODING_UTF8) };
        if ok == 0 {
            return None;
        }
        // SAFETY: on success CFStringGetCString NUL-terminates `buf`.
        unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
    } else if type_id == unsafe { CFDataGetTypeID() } {
        // SAFETY: `value` is a CFData; the pointer is valid for `len` bytes
        // while `value` is alive, which outlasts this borrow.
        let bytes = unsafe {
            let len = CFDataGetLength(value).max(0) as usize;
            let ptr = CFDataGetBytePtr(value);
            if ptr.is_null() { &[][..] } else { std::slice::from_raw_parts(ptr, len) }
        };
        let bytes = bytes.split(|&b| b == 0).next().unwrap_or_default();
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        return None;
    };
    let text = text.trim();
    if text.is_empty() { None } else { Some(text.to_string()) }
}

// --- Cheap sysctl/libproc lookups ---

/// Number of processes, via `proc_listallpids` with no buffer (which just
/// returns the count). Avoids having `sysinfo` load details for every
/// process on the machine only to count them.
pub fn process_count() -> Option<usize> {
    // SAFETY: a null buffer of size 0 is the documented way to ask for the
    // count only.
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    usize::try_from(n).ok().filter(|&n| n > 0)
}

/// `hw.model` (e.g. `Mac16,8`) via `sysctlbyname`, without spawning
/// `/usr/sbin/sysctl`.
pub fn hw_model() -> Option<String> {
    let mut buf = [0u8; 256];
    let mut size = buf.len();
    // SAFETY: `buf`/`size` describe a valid output buffer; no new value is
    // set (newp/newlen are null/0).
    let rc = unsafe {
        libc::sysctlbyname(c"hw.model".as_ptr(), buf.as_mut_ptr() as *mut c_void, &mut size, std::ptr::null_mut(), 0)
    };
    if rc != 0 {
        return None;
    }
    let bytes = buf[..size.min(buf.len())].split(|&b| b == 0).next().unwrap_or_default();
    let model = String::from_utf8_lossy(bytes).trim().to_string();
    if model.is_empty() { None } else { Some(model) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_lookup_never_returns_an_empty_name() {
        assert!(gpu_name().is_none_or(|n| !n.trim().is_empty()));
    }

    #[test]
    fn process_count_is_positive_when_available() {
        assert!(process_count().is_none_or(|n| n > 0));
    }

    #[test]
    fn hw_model_has_no_trailing_nul() {
        assert!(hw_model().is_none_or(|m| !m.contains('\0') && !m.is_empty()));
    }
}
