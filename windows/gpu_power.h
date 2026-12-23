#pragma once
// NVIDIA lowers its clocks while the desktop is quiet, and then each picture takes two to four
// times longer to encode. A driver profile for this program alone keeps them up while it runs.
#include <windows.h>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>

namespace gpu_power {
// Layouts and numbers from NVIDIA's public nvapi.h (MIT).
using Text = uint16_t[2048];
#pragma pack(push, 4)
struct Profile {
    uint32_t version;
    Text name;
    uint32_t gpuSupport, isPredefined, applications, settings;
};
struct Application {
    uint32_t version, isPredefined;
    Text name, friendlyName, launcher;
};
struct Setting {
    uint32_t version;
    Text name;
    uint32_t id, type, location, isCurrentPredefined, isPredefinedValid;
    union {
        uint32_t number;
        uint8_t bytes[4100];
    } predefined, current;
};
#pragma pack(pop)
static_assert(sizeof(Profile) == 4116, "NVDRS_PROFILE_V1");
static_assert(sizeof(Application) == 12296, "NVDRS_APPLICATION_V1");
static_assert(sizeof(Setting) == 12320, "NVDRS_SETTING_V1");

constexpr uint32_t kPowerMode = 0x1057EB71, kPreferMaximum = 1;
constexpr int kExecutableNotFound = -166;
constexpr wchar_t kProfileName[] = L"Stream screen capture";

template <class T> std::unique_ptr<T> versioned() {
    auto value = std::make_unique<T>();
    value->version = uint32_t(sizeof(T)) | 1u << 16;
    return value;
}
inline void put(Text& to, const wchar_t* from) {
    memset(to, 0, sizeof to);
    for (size_t i = 0; from[i] && i < 2047; ++i) to[i] = uint16_t(from[i]);
}

class Driver {
public:
    Driver() {
        library_ = LoadLibraryExW(L"nvapi64.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (!library_) return;
        query_ = reinterpret_cast<Query>(reinterpret_cast<void*>(GetProcAddress(library_, "nvapi_QueryInterface")));
        if (!query_ || call<>(0x0150e828)) return; // Initialize
        started_ = true;
        if (call<void**>(0x0694d52e, &session_)) session_ = nullptr; // CreateSession
        else if (call<void*>(0x375dbd6b, session_)) close(); // LoadSettings
    }
    ~Driver() {
        close();
        if (started_) call<>(0xd22bdd7e); // Unload
        if (library_) FreeLibrary(library_);
    }
    Driver(const Driver&) = delete;
    Driver& operator=(const Driver&) = delete;

    bool ready() const { return session_; }

    // The profile the driver applies to this program.
    int find(const wchar_t* path, void*& profile) {
        Text name;
        put(name, path);
        auto application = versioned<Application>();
        return call<void*, uint16_t*, void**, Application*>(0xeee566b2, session_, name, &profile, application.get());
    }
    void* own() {
        Text name;
        put(name, kProfileName);
        void* profile = nullptr;
        return call<void*, uint16_t*, void**>(0x7e4a9a0b, session_, name, &profile) ? nullptr : profile;
    }
    int create(void*& profile) {
        auto info = versioned<Profile>();
        put(info->name, kProfileName);
        return call<void*, Profile*, void**>(0xcc176068, session_, info.get(), &profile);
    }
    int include(void* profile, const wchar_t* path) {
        auto application = versioned<Application>();
        put(application->name, path);
        return call<void*, void*, Application*>(0x4347a9de, session_, profile, application.get());
    }
    int preferMaximum(void* profile) {
        auto setting = versioned<Setting>();
        setting->id = kPowerMode;
        setting->current.number = kPreferMaximum;
        return call<void*, void*, Setting*>(0x577dd202, session_, profile, setting.get());
    }
    int remove(void* profile) { return call<void*, void*>(0x17093206, session_, profile); }
    int save() { return call<void*>(0xfcbc7e14, session_); }

private:
    using Query = void*(__cdecl*)(uint32_t);
    template <class... Args> int call(uint32_t id, Args... args) {
        auto function = reinterpret_cast<int(__cdecl*)(Args...)>(query_(id));
        return function ? function(args...) : -3; // NVAPI_NO_IMPLEMENTATION
    }
    void close() {
        if (session_) call<void*>(0xdad9cff8, session_); // DestroySession
        session_ = nullptr;
    }
    HMODULE library_ = nullptr;
    Query query_ = nullptr;
    void* session_ = nullptr;
    bool started_ = false;
};

// Once per installed copy, before any device exists: the driver reads the profile when one opens.
// STREAM_GPU_POWER=normal removes it. A mode chosen by hand in the NVIDIA panel is kept.
inline void prepare() {
    const char* wanted = getenv("STREAM_GPU_POWER");
    const bool normal = wanted && !strcmp(wanted, "normal");
    Driver driver;
    if (!driver.ready()) {
        fprintf(stderr, "gpu_power=normal reason=no_nvidia\n");
        return;
    }
    void* profile = driver.own();
    if (normal) {
        const int status = profile ? driver.remove(profile) : 0;
        fprintf(stderr, "gpu_power=normal reason=disabled status=%d\n", status ? status : profile ? driver.save() : 0);
        return;
    }
    wchar_t path[2048];
    const DWORD length = GetModuleFileNameW(nullptr, path, 2048);
    if (!length || length >= 2048) return;
    // The driver compares lower-case paths with forward slashes.
    CharLowerBuffW(path, length);
    for (DWORD i = 0; i < length; ++i)
        if (path[i] == L'\\') path[i] = L'/';

    void* current = nullptr;
    const int found = driver.find(path, current);
    if (!found) {
        fprintf(stderr, "gpu_power=%s\n", current == profile ? "maximum" : "normal reason=other_profile");
        return;
    }
    int status = found == kExecutableNotFound ? 0 : found;
    if (!status && !profile) {
        status = driver.create(profile);
        if (!status) status = driver.preferMaximum(profile);
    }
    if (!status) status = driver.include(profile, path);
    if (!status) status = driver.save();
    if (status) fprintf(stderr, "gpu_power=normal reason=refused status=%d\n", status);
    else fprintf(stderr, "gpu_power=maximum installed=1\n");
}
} // namespace gpu_power
