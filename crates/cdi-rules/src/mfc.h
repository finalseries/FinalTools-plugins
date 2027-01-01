// What CrystalDiskInfo's rules use of MFC, and of its own helpers. A newer version that uses more does not compile.
#pragma once
#define UNICODE
#define _UNICODE
#define NOMINMAX
#include <windows.h>
#include <tchar.h>

#include <algorithm>
#include <string>
#include <vector>

class CString {
    std::wstring text;

public:
    CString() {}
    CString(const wchar_t *from) : text(from) {}
    operator const wchar_t *() const { return text.c_str(); }
    bool operator==(const wchar_t *other) const { return text == other; }
    int Find(const wchar_t *what, int from = 0) const {
        size_t at = text.find(what, from);
        return at == text.npos ? -1 : (int)at;
    }
    CString &MakeUpper() {
        for (wchar_t &c : text) c = towupper(c);
        return *this;
    }
    int CompareNoCase(const wchar_t *other) const { return _wcsicmp(text.c_str(), other); }
    CString Right(int n) const { return text.substr(text.size() - std::min<size_t>(n, text.size())).c_str(); }
};
template <class T, class Given> struct CArray : std::vector<T> {};
struct CStringArray : std::vector<CString> {};

// AtaSmart.h only points to these.
struct NVME_PORT_20;
struct NVME_PORT_40;
struct NVME_ID;

// Priscilla/UtilityFx.h: the six bytes of a raw value, the least first.
inline ULONG64 B8toB64le(const BYTE (&v)[6]) {
    ULONG64 all = 0;
    for (int i = 5; i >= 0; i--) all = all << 8 | v[i];
    return all;
}
inline DWORD B8toB32le(const BYTE (&v)[6]) { return (DWORD)B8toB64le(v); }
inline INT B8toINTle(const BYTE (&v)[6]) { return (INT)B8toB32le(v); }
inline USHORT B8toB16le(const BYTE (&v)[6]) { return (USHORT)B8toB64le(v); }
inline DWORD B8toB32(BYTE a, BYTE b = 0, BYTE c = 0, BYTE d = 0) { return a | b << 8 | c << 16 | (DWORD)d << 24; }
inline ULONG64 B8toB64(BYTE a, BYTE b = 0, BYTE c = 0, BYTE d = 0, BYTE e = 0, BYTE f = 0, BYTE g = 0, BYTE h = 0) {
    return B8toB32(a, b, c, d) | (ULONG64)B8toB32(e, f, g, h) << 32;
}
