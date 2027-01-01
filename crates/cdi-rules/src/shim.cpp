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
        // Which maker's it is is told by its attributes, and what they mean by the maker.
        rules.FillSmartData(&disk);
        rules.CheckSsdSupport(disk);
        rules.FillSmartData(&disk);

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
