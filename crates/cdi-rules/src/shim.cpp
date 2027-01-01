// Calls the rules for one disk. Nothing here asks a disk, nor do they.
#include "mfc.h"

#define protected public
#include "AtaSmart.h"
#undef protected
#include "rules.inc"

CAtaSmart::CAtaSmart() {}
CAtaSmart::~CAtaSmart() {}

// As in lib.rs. What is not known is -1.
struct Said {
    wchar_t key[40];
    int vendor;
    int life;
    int hours;
    int starts;
    int temperature;
    int written;
    int read;
    int nand;
};

// Where the rules contradict themselves (UPSTREAM.md). `upper` is the model.
static bool is_old_corsair(const CString &upper, const wchar_t *firmware) {
    wchar_t *end;
    double version = wcstod(firmware, &end);
    while (*end == L' ') end++;
    return upper.Find(L"CORSAIR PERFORMANCE PRO") == 0 && end != firmware && !*end && version > 0 && version < 1.059;
}

static void mend(CAtaSmart::ATA_SMART_INFO &disk, const CString &upper) {
    if (upper.Find(L"Z400S 2.5") >= 0 && disk.DiskVendorId == CAtaSmart::SSD_VENDOR_SANDISK) disk.Life = -1;

    ULONG64 per = 0;
    switch (disk.DiskVendorId) {
    case CAtaSmart::SSD_VENDOR_KINGSTON:
        per = disk.HostReadsWritesUnit == CAtaSmart::HOST_READS_WRITES_32MB ? 32 : 0;
        break;
    case CAtaSmart::SSD_VENDOR_MICRON_MU03:
    case CAtaSmart::SSD_VENDOR_SILICONMOTION:
    case CAtaSmart::SSD_VENDOR_SCY:
        per = 32;
        break;
    case CAtaSmart::SSD_VENDOR_RECADATA:
        per = 1;
        break;
    }
    for (DWORD i = 0; per && i < disk.AttributeCount; i++) {
        if (disk.Attribute[i].Id != 0xF5) continue;
        ULONG64 written = B8toB64le(disk.Attribute[i].RawValue) / per;
        disk.NandWrites = written <= INT_MAX ? (INT)written : -1;
    }
}

// Whether it could be done. `page` are the 512 bytes of the attributes.
extern "C" bool cdi_rules_read(const wchar_t *model, const wchar_t *firmware, bool ssd, const BYTE *page, Said *said) {
    try {
        static_assert(sizeof(CAtaSmart::ATA_SMART_INFO::SmartReadData) == 512, "a page");
        CAtaSmart rules;
        CAtaSmart::ATA_SMART_INFO disk;
        disk.Model = model;
        disk.FirmwareRev = firmware;
        disk.IsSsd = ssd;
        memcpy(disk.SmartReadData, page, 512);
        // As AddDisk does. Of what else it has from the disk, that is of the years before 2008, a newer one is assumed.
        disk.Life = disk.HostWrites = disk.HostReads = disk.NandWrites = disk.GBytesErased = disk.WearLevelingCount = -1;
        disk.DetectedPowerOnHours = disk.MeasuredPowerOnHours = disk.PowerOnRawValue = -1;
        disk.TemperatureMultiplier = 1.0;
        disk.DetectedTimeUnitType = disk.MeasuredTimeUnitType =
            rules.GetTimeUnitType(disk.Model, disk.FirmwareRev, 8, CAtaSmart::TRANSFER_MODE_SATA_600);
        CString upper = disk.Model;
        upper.MakeUpper();
        if (is_old_corsair(upper, disk.FirmwareRev))
            disk.DetectedTimeUnitType = disk.MeasuredTimeUnitType = CAtaSmart::POWER_ON_10_MINUTES;
        // Which maker's it is is told by its attributes, and what they mean by the maker.
        rules.FillSmartData(&disk);
        rules.CheckSsdSupport(disk);
        rules.FillSmartData(&disk);
        mend(disk, upper);

        *said = {};
        wcsncpy_s(said->key, disk.SmartKeyName, _TRUNCATE);
        said->vendor = disk.DiskVendorId;
        said->life = disk.Life;
        said->hours = disk.MeasuredPowerOnHours;
        said->starts = disk.PowerOnCount ? (int)disk.PowerOnCount : -1;
        said->temperature = disk.Temperature ? disk.Temperature : -1000;
        said->written = disk.HostWrites;
        said->read = disk.HostReads;
        said->nand = disk.NandWrites;
        return true;
    } catch (...) {
        return false;
    }
}

extern "C" int cdi_rules_ssd_general() { return CAtaSmart::SSD_GENERAL; }
