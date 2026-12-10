#!/usr/bin/env python3
"""Read a Windows PE file's four-part version without executing the binary."""

from __future__ import annotations

import ctypes
import sys
from ctypes import wintypes
from pathlib import Path


class _VSFixedFileInfo(ctypes.Structure):
    _fields_ = [
        ("dwSignature", wintypes.DWORD),
        ("dwStrucVersion", wintypes.DWORD),
        ("dwFileVersionMS", wintypes.DWORD),
        ("dwFileVersionLS", wintypes.DWORD),
        ("dwProductVersionMS", wintypes.DWORD),
        ("dwProductVersionLS", wintypes.DWORD),
        ("dwFileFlagsMask", wintypes.DWORD),
        ("dwFileFlags", wintypes.DWORD),
        ("dwFileOS", wintypes.DWORD),
        ("dwFileType", wintypes.DWORD),
        ("dwFileSubtype", wintypes.DWORD),
        ("dwFileDateMS", wintypes.DWORD),
        ("dwFileDateLS", wintypes.DWORD),
    ]


def read_windows_file_version(path: Path) -> str:
    """Return the PE file version as MAJOR.MINOR.BUILD.REVISION."""
    if sys.platform != "win32":
        raise RuntimeError("Windows PE version resources are only available on Windows.")

    file_path = str(path.resolve(strict=True))
    version_api = ctypes.WinDLL("version", use_last_error=True)

    get_size = version_api.GetFileVersionInfoSizeW
    get_size.argtypes = (wintypes.LPCWSTR, ctypes.POINTER(wintypes.DWORD))
    get_size.restype = wintypes.DWORD

    get_info = version_api.GetFileVersionInfoW
    get_info.argtypes = (wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p)
    get_info.restype = wintypes.BOOL

    query_value = version_api.VerQueryValueW
    query_value.argtypes = (
        ctypes.c_void_p,
        wintypes.LPCWSTR,
        ctypes.POINTER(ctypes.c_void_p),
        ctypes.POINTER(wintypes.UINT),
    )
    query_value.restype = wintypes.BOOL

    ignored_handle = wintypes.DWORD()
    size = get_size(file_path, ctypes.byref(ignored_handle))
    if not size:
        raise ctypes.WinError(ctypes.get_last_error())

    version_data = ctypes.create_string_buffer(size)
    if not get_info(file_path, 0, size, ctypes.cast(version_data, ctypes.c_void_p)):
        raise ctypes.WinError(ctypes.get_last_error())

    value = ctypes.c_void_p()
    value_length = wintypes.UINT()
    if not query_value(
        ctypes.cast(version_data, ctypes.c_void_p),
        "\\",
        ctypes.byref(value),
        ctypes.byref(value_length),
    ):
        raise ctypes.WinError(ctypes.get_last_error())
    if not value.value or value_length.value < ctypes.sizeof(_VSFixedFileInfo):
        raise RuntimeError(f"Invalid Windows version resource in {file_path}")

    info = ctypes.cast(value, ctypes.POINTER(_VSFixedFileInfo)).contents
    if info.dwSignature != 0xFEEF04BD:
        raise RuntimeError(f"Unrecognized Windows version resource in {file_path}")

    major = (info.dwFileVersionMS >> 16) & 0xFFFF
    minor = info.dwFileVersionMS & 0xFFFF
    build = (info.dwFileVersionLS >> 16) & 0xFFFF
    revision = info.dwFileVersionLS & 0xFFFF
    return f"{major}.{minor}.{build}.{revision}"
