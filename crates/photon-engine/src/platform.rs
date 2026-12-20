// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Platform tweaks for accurate timing.

/// On Windows the default timer resolution is ~15.6 ms, which would distort
/// open-loop arrival schedules. Request 1 ms resolution while a run is active.
pub struct TimerResolution {
    #[cfg(windows)]
    active: bool,
}

impl TimerResolution {
    pub fn high() -> Self {
        #[cfg(windows)]
        {
            // SAFETY: timeBeginPeriod has no memory-safety preconditions; it is paired with
            // timeEndPeriod in Drop.
            let rc = unsafe { windows_sys::Win32::Media::timeBeginPeriod(1) };
            TimerResolution { active: rc == 0 }
        }
        #[cfg(not(windows))]
        {
            TimerResolution {}
        }
    }
}

impl Drop for TimerResolution {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.active {
            // SAFETY: matches the successful timeBeginPeriod(1) above.
            unsafe {
                windows_sys::Win32::Media::timeEndPeriod(1);
            }
        }
    }
}
