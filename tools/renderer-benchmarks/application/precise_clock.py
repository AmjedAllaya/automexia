"""Wall and monotonic clocks fine enough to check one against the other.

Evidence is rejected when the two disagree by more than a millisecond. Before
Python 3.13 the standard clocks on Windows advance in steps of about 16 ms, so
there they cannot be used for that.
"""

import sys
import time

# The performance counter is monotonic everywhere and fine on every version.
monotonic_ns = time.perf_counter_ns

if sys.platform == 'win32' and sys.version_info < (3, 13):
    import ctypes

    # 1601-01-01 to 1970-01-01 in the 100 ns units Windows counts in.
    _UNIX_EPOCH = 116_444_736_000_000_000
    _read = ctypes.WinDLL('kernel32').GetSystemTimePreciseAsFileTime
    _read.argtypes = (ctypes.c_void_p,)
    _read.restype = None

    def wall_ns():
        ticks = ctypes.c_uint64()
        _read(ctypes.byref(ticks))
        return (ticks.value - _UNIX_EPOCH) * 100
else:
    wall_ns = time.time_ns
