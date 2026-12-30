// Uses the driver in the test machine as programs do: plays into our speaker with WASAPI and records it with
// the loopback of Windows. Every command ends with 0 only if what it checks holds.
//
//   probe list                                  the speakers and microphones; * marks the default
//   probe loopback <seconds> [level %] [mute]   plays 997 Hz of amplitude 0.5 and then clicks, and records both
//   probe loopback <seconds> real [short]       the same on the real speaker, to know what the test machine can do;
//                                               short: with the shortest period it has, as SoundStudio plays
//   probe mixed <seconds>                       two programs play at once, and both are recorded whole
//   probe controls                              volume and mute of the driver, and that Windows hears of a change
//   probe exclusive                             whether a program may have the speaker for itself
//   probe buffers                               streams with buffers of every size, also huge ones
//   probe cycle <times>                         opens and closes playback and recording
//   probe through <seconds>                     plays 997 Hz into the default speaker, which must be ours, and
//                                               records it before and after SoundStudio; only a break that
//                                               was not there before, while the machine kept up, is a failure;
//                                               on a machine that never keeps up there is no answer
//   probe choose own | real                     makes that one the default speaker
#define NOMINMAX
#include <windows.h>
#include <initguid.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <devicetopology.h>
#include <endpointvolume.h>
#include <functiondiscoverykeys_devpkey.h>
#include <avrt.h>
#include <ks.h>
#include <ksmedia.h>
#include <setupapi.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cwchar>
#include <string>
#include <thread>
#include <vector>

namespace {

// Written by the INF.
constexpr PROPERTYKEY kOwnSpeaker = {{0x6E3C0B5A, 0x9D47, 0x4C1E, {0x8F, 0x62, 0x2A, 0x7B, 0x51, 0xD0, 0xC9, 0x83}}, 2};
constexpr wchar_t kName[] = L"SoundStudio (Virtual Speaker)";
constexpr ULONG kMaxBuffer = 48 * 4096;
constexpr double kPi = 3.14159265358979323846;
// Not 1 kHz: a lost period of 10 ms would be exactly ten waves of that, and nobody would see it.
constexpr double kHertz = 997;
constexpr float kAmplitude = 0.5f;
constexpr float kClick = 0.9f;

[[noreturn]] void Fail(const char* what, long code = 0) {
    std::printf("FAILED: %s (0x%08lX)\n", what, static_cast<unsigned long>(code));
    std::fflush(stdout);
    std::_Exit(1);
}
void Ok(HRESULT result, const char* what) {
    if (FAILED(result)) Fail(what, result);
}

double Now() {
    LARGE_INTEGER count, frequency;
    QueryPerformanceCounter(&count);
    QueryPerformanceFrequency(&frequency);
    return static_cast<double>(count.QuadPart) / static_cast<double>(frequency.QuadPart);
}

void Hurry() {
    DWORD task = 0;
    AvSetMmThreadCharacteristicsW(L"Pro Audio", &task);
    timeBeginPeriod(1);
}

// --- Finding the speaker ---

IMMDeviceEnumerator* Devices() {
    IMMDeviceEnumerator* devices = nullptr;
    Ok(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL, IID_PPV_ARGS(&devices)), "device list");
    return devices;
}

std::vector<IMMDevice*> Endpoints(EDataFlow flow) {
    IMMDeviceCollection* list = nullptr;
    Ok(Devices()->EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE, &list), "endpoints");
    UINT count = 0;
    list->GetCount(&count);
    std::vector<IMMDevice*> all(count);
    for (UINT i = 0; i < count; ++i) Ok(list->Item(i, &all[i]), "endpoint");
    return all;
}

PROPVARIANT Property(IMMDevice* device, const PROPERTYKEY& key) {
    IPropertyStore* store = nullptr;
    Ok(device->OpenPropertyStore(STGM_READ, &store), "properties");
    PROPVARIANT value;
    PropVariantInit(&value);
    Ok(store->GetValue(key, &value), "property");
    store->Release();
    return value;
}

std::wstring NameOf(IMMDevice* device) {
    const PROPVARIANT name = Property(device, PKEY_Device_FriendlyName);
    return name.vt == VT_LPWSTR ? name.pwszVal : L"";
}

bool IsOurs(IMMDevice* device) {
    const PROPVARIANT own = Property(device, kOwnSpeaker);
    return own.vt == VT_UI4 && own.ulVal == 1;
}

IMMDevice* OurSpeaker() {
    for (IMMDevice* device : Endpoints(eRender)) {
        if (IsOurs(device)) return device;
    }
    Fail("the speaker of SoundStudio is not there");
}

IMMDevice* RealSpeaker() {
    for (IMMDevice* device : Endpoints(eRender)) {
        if (!IsOurs(device)) return device;
    }
    Fail("there is no other speaker");
}

template <class T>
T* Open(IMMDevice* device) {
    T* made = nullptr;
    Ok(device->Activate(__uuidof(T), CLSCTX_ALL, nullptr, reinterpret_cast<void**>(&made)), "activate");
    return made;
}

int List() {
    int ours = 0;
    size_t microphones = 0;
    for (const EDataFlow flow : {eRender, eCapture}) {
        std::wstring usual;
        IMMDevice* first = nullptr;
        if (SUCCEEDED(Devices()->GetDefaultAudioEndpoint(flow, eConsole, &first))) usual = NameOf(first);
        const std::vector<IMMDevice*> all = Endpoints(flow);
        for (IMMDevice* device : all) {
            const std::wstring name = NameOf(device);
            const bool own = IsOurs(device);
            std::printf("%s %ls%s\n", name == usual ? "*" : " ", name.c_str(), own ? "   <- OWN_SPEAKER" : "");
            if (own && flow == eRender && name == kName) ++ours;
            if (flow == eCapture && name.find(L"Virtual Speaker") != std::wstring::npos) ++microphones;
        }
        std::printf("%zu %s\n", all.size(), flow == eRender ? "speakers" : "microphones");
    }
    if (ours != 1) Fail("there is not exactly one speaker of SoundStudio", ours);
    if (microphones) Fail("the driver made a microphone", static_cast<long>(microphones));
    return 0;
}

// --- Playing and recording ---

struct Player {
    // When Windows had taken everything before the player came: with breaks, the machine was too slow, not the driver.
    std::vector<double> starved;
    double worst_pause = 0;
    std::vector<double> clicks;
};

// The tone for `seconds`, then silence with a click now and then, until `end`.
void Play(const std::atomic<bool>& end, double seconds, Player& player, IMMDevice* into, double hertz = kHertz,
          float amplitude = kAmplitude, bool shortest = false) {
    Ok(CoInitializeEx(nullptr, COINIT_MULTITHREADED), "COM");
    Hurry();
    IAudioClient* client = Open<IAudioClient>(into);
    WAVEFORMATEX* format = nullptr;
    Ok(client->GetMixFormat(&format), "format");
    UINT32 usual = 0, unit = 0, least = 0, most = 0;
    if (shortest) {
        IAudioClient3* short_client = nullptr;
        Ok(client->QueryInterface(IID_PPV_ARGS(&short_client)), "short periods");
        Ok(short_client->GetSharedModeEnginePeriod(format, &usual, &unit, &least, &most), "periods");
        Ok(short_client->InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, least, format, nullptr), "short period");
        short_client->Release();
        std::printf("a period of %u frames\n", least);
    } else Ok(client->Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, format, nullptr), "playback");
    HANDLE ready = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    Ok(client->SetEventHandle(ready), "event");
    UINT32 size = 0;
    Ok(client->GetBufferSize(&size), "buffer size");
    IAudioRenderClient* render = nullptr;
    Ok(client->GetService(IID_PPV_ARGS(&render)), "render");
    REFERENCE_TIME period = 0;
    Ok(client->GetDevicePeriod(&period, nullptr), "period");
    // Two periods wait, as in SoundStudio.
    const UINT32 keep = std::min<UINT32>(size, shortest ? 2 * least : static_cast<UINT32>(2 * period * format->nSamplesPerSec / 10'000'000));
    const auto tone = static_cast<uint64_t>(seconds * format->nSamplesPerSec);
    // Not a multiple of the period, so that the clicks fall on every part of it.
    const uint64_t apart = format->nSamplesPerSec / 4 + 131;
    uint64_t at = 0;
    double before = Now();
    bool started = false;
    while (!end) {
        UINT32 waiting = 0;
        Ok(client->GetCurrentPadding(&waiting), "padding");
        const double now = Now();
        if (started) {
            player.worst_pause = std::max(player.worst_pause, now - before);
            if (waiting == 0) player.starved.push_back(now);
        }
        before = now;
        const UINT32 frames = waiting < keep ? keep - waiting : 0;
        if (frames) {
            BYTE* data = nullptr;
            Ok(render->GetBuffer(frames, &data), "room");
            auto* out = reinterpret_cast<float*>(data);
            bool click = false;
            for (UINT32 i = 0; i < frames; ++i, ++at) {
                float sample = 0;
                if (at < tone) {
                    sample = static_cast<float>(amplitude * std::sin(2 * kPi * hertz * static_cast<double>(at % format->nSamplesPerSec) / format->nSamplesPerSec));
                } else if (at > tone && (at - tone) % apart == 0) {
                    sample = kClick;
                    click = true;
                }
                for (WORD c = 0; c < format->nChannels; ++c) *out++ = sample;
            }
            if (click) player.clicks.push_back(Now());
            Ok(render->ReleaseBuffer(frames, 0), "sound");
        }
        if (!started) Ok(client->Start(), "start");
        started = true;
        WaitForSingleObject(ready, 100);
    }
    client->Stop();
    render->Release();
    client->Release();
    CloseHandle(ready);
}

struct Recording {
    std::vector<float> samples;  // the first channel
    double rate = 0;
    std::vector<double> gaps;  // when Windows says that the recorder came too late
    std::vector<double> clicks;
    std::vector<std::pair<size_t, double>> arrived;  // the first sample of each packet, and when it came

    double When(size_t sample) const {
        const auto next = std::upper_bound(arrived.begin(), arrived.end(), sample, [](size_t s, const auto& a) { return s < a.first; });
        return next == arrived.begin() ? 0 : std::prev(next)->second;
    }
    // By the clock of the computer. The first second is left out: a recording may begin with a backlog.
    double RealRate() const {
        const auto first = std::find_if(arrived.begin(), arrived.end(), [&](const auto& a) { return a.second > arrived.front().second + 1; });
        if (first == arrived.end() || first == std::prev(arrived.end())) return 0;
        return static_cast<double>(arrived.back().first - first->first) / (arrived.back().second - first->second);
    }
};

// The clicks are louder than the tone.
Recording Record(double seconds, IMMDevice* from) {
    Recording result;
    Hurry();
    IAudioClient* client = Open<IAudioClient>(from);
    WAVEFORMATEX* format = nullptr;
    Ok(client->GetMixFormat(&format), "format");
    Ok(client->Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, format, nullptr),
       "loopback");
    HANDLE ready = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    Ok(client->SetEventHandle(ready), "event");
    IAudioCaptureClient* capture = nullptr;
    Ok(client->GetService(IID_PPV_ARGS(&capture)), "capture");
    result.rate = format->nSamplesPerSec;
    // Moving an hour of sound to a larger place would take longer than Windows waits.
    result.samples.reserve(static_cast<size_t>((seconds + 1) * result.rate));
    result.arrived.reserve(static_cast<size_t>((seconds + 1) * 400));
    const double began = Now();
    Ok(client->Start(), "start");
    bool first = true;
    while (Now() - began < seconds) {
        // Long enough for a computer that has just woken.
        if (WaitForSingleObject(ready, 20'000) != WAIT_OBJECT_0) Fail("Windows records nothing");
        for (;;) {
            BYTE* data = nullptr;
            UINT32 frames = 0;
            DWORD flags = 0;
            const HRESULT got = capture->GetBuffer(&data, &frames, &flags, nullptr, nullptr);
            if (got == AUDCLNT_S_BUFFER_EMPTY) break;
            Ok(got, "sound");
            const double now = Now();
            if (!first && (flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY)) result.gaps.push_back(now);
            first = false;
            result.arrived.emplace_back(result.samples.size(), now);
            for (UINT32 i = 0; i < frames; ++i) {
                const float sample = flags & AUDCLNT_BUFFERFLAGS_SILENT ? 0 : reinterpret_cast<float*>(data)[i * format->nChannels];
                result.samples.push_back(sample);
                if (sample > 0.7f) result.clicks.push_back(now);
            }
            Ok(capture->ReleaseBuffer(frames), "release");
        }
    }
    client->Stop();
    capture->Release();
    client->Release();
    CloseHandle(ready);
    return result;
}

// Looks on every processor whether a thread of the highest class for sound gets to run every millisecond.
class Watch {
public:
    struct Stall { double when, pause; };
    Watch() : stalls_(std::max(1u, std::thread::hardware_concurrency())) {
        for (size_t i = 0; i < stalls_.size(); ++i) {
            threads_.emplace_back([this, i] {
                SetThreadAffinityMask(GetCurrentThread(), DWORD_PTR{1} << i);
                Hurry();
                for (double before = Now(); !end_;) {
                    Sleep(1);
                    const double now = Now();
                    if (now - before > kLate) stalls_[i].push_back({now, now - before});
                    before = now;
                }
            });
        }
    }
    std::vector<Stall> Stop() {
        end_ = true;
        for (std::thread& thread : threads_) thread.join();
        std::vector<Stall> all;
        for (const auto& one : stalls_) all.insert(all.end(), one.begin(), one.end());
        double worst = 0;
        for (const Stall& stall : all) worst = std::max(worst, stall.pause);
        std::printf("the machine kept a thread waiting for more than %.0f ms %zu times, %.0f ms at worst\n", 1000 * kLate, all.size(), 1000 * worst);
        return all;
    }

private:
    // SoundStudio has two short periods waiting in the real speaker, 5.3 ms.
    static constexpr double kLate = 0.005;
    std::atomic<bool> end_{false};
    std::vector<std::vector<Stall>> stalls_;
    std::vector<std::thread> threads_;
};

struct Break {
    size_t at;
    double when;
    double silent;  // seconds of nothing at all that follow
};

// A clean tone obeys x[n+1] = 2 cos(w) x[n] - x[n-1]; a lost or repeated sample does not. What is less than 20 ms
// apart is one break.
std::vector<Break> FindBreaks(const Recording& recording, size_t from, size_t to, double tolerance) {
    const auto& x = recording.samples;
    const double turn = 2 * std::cos(2 * kPi * kHertz / recording.rate);
    const auto apart = static_cast<size_t>(recording.rate / 50);
    std::vector<Break> breaks;
    size_t last = 0;
    for (size_t i = from; i < to; ++i) {
        if (std::abs(x[i + 1] - turn * x[i] + x[i - 1]) <= tolerance) continue;
        if (breaks.empty() || i - last > apart) breaks.push_back({i, recording.When(i), 0});
        last = i;
        size_t quiet = i + 1;
        while (quiet < to && std::abs(x[quiet]) < 1e-5f) ++quiet;
        if (quiet - i > 10) {
            breaks.back().silent += static_cast<double>(quiet - i) / recording.rate;
            last = i = quiet;
        }
    }
    return breaks;
}

template <class T, class When>
const T* Around(const std::vector<T>& all, double from, double to, When when) {
    const auto found = std::find_if(all.begin(), all.end(), [&](const T& one) { return when(one) >= from && when(one) <= to; });
    return found == all.end() ? nullptr : &*found;
}
bool Any(const std::vector<double>& all, double from, double to) {
    return Around(all, from, to, [](double t) { return t; }) != nullptr;
}

// How fast a speaker really plays, by the clock of the computer.
class Pace {
public:
    explicit Pace(IMMDevice* speaker) : client_(Open<IAudioClient>(speaker)) {
        WAVEFORMATEX* format = nullptr;
        Ok(client_->GetMixFormat(&format), "format");
        rate_ = format->nSamplesPerSec;
        Ok(client_->Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10'000'000, 0, format, nullptr), "pace");
        Ok(client_->GetService(IID_PPV_ARGS(&clock_)), "clock");
        Ok(client_->GetService(IID_PPV_ARGS(&render_)), "render");
        Ok(client_->GetBufferSize(&size_), "buffer size");
        Fill();
        Ok(client_->Start(), "start");
        Sleep(500);
        began_ = Read();
        // It only moves while there is something to play. One second waits, so this need not hurry.
        filling_ = std::thread([this] {
            for (; !end_; Sleep(100)) Fill();
        });
    }
    double Stop() {
        const auto now = Read();
        end_ = true;
        filling_.join();
        client_->Stop();
        return rate_ * (now.first - began_.first) / (now.second - began_.second);
    }

private:
    void Fill() {
        UINT32 waiting = 0;
        BYTE* data = nullptr;
        Ok(client_->GetCurrentPadding(&waiting), "padding");
        Ok(render_->GetBuffer(size_ - waiting, &data), "room");
        Ok(render_->ReleaseBuffer(size_ - waiting, AUDCLNT_BUFFERFLAGS_SILENT), "silence");
    }
    // Seconds played, and when.
    std::pair<double, double> Read() const {
        UINT64 frequency = 1, position = 0, when = 0;
        Ok(clock_->GetFrequency(&frequency), "clock");
        Ok(clock_->GetPosition(&position, &when), "clock");
        return {static_cast<double>(position) / static_cast<double>(frequency), static_cast<double>(when) / 1e7};
    }
    IAudioClient* client_;
    IAudioClock* clock_ = nullptr;
    IAudioRenderClient* render_ = nullptr;
    UINT32 size_ = 0;
    std::atomic<bool> end_{false};
    std::thread filling_;
    double rate_ = 0;
    std::pair<double, double> began_;
};

int Loopback(double seconds, double level, bool mute, IMMDevice* speaker, bool shortest) {
    // The volume is given back even if something fails afterwards: nothing between here and there ends the program
    // but a broken Windows.
    IAudioEndpointVolume* volume = Open<IAudioEndpointVolume>(speaker);
    float old_level = 0;
    BOOL old_mute = FALSE;
    Ok(volume->GetMasterVolumeLevelScalar(&old_level), "volume");
    Ok(volume->GetMute(&old_mute), "mute");
    Ok(volume->SetMasterVolumeLevelScalar(static_cast<float>(level / 100), nullptr), "volume");
    Ok(volume->SetMute(mute, nullptr), "mute");
    float decibels = 0;
    BOOL muted = FALSE;
    DWORD hardware = 0;
    volume->GetMasterVolumeLevel(&decibels);
    volume->GetMute(&muted);
    volume->QueryHardwareSupport(&hardware);

    std::atomic<bool> end{false};
    Player player;
    constexpr double kClicksFor = 8;
    Watch watch;
    std::thread playing([&] { Play(end, seconds, player, speaker, kHertz, kAmplitude, shortest); });
    const Recording recording = Record(seconds + kClicksFor, speaker);
    end = true;
    playing.join();
    const std::vector<Watch::Stall> stalls = watch.Stop();
    volume->SetMasterVolumeLevelScalar(old_level, nullptr);
    volume->SetMute(old_mute, nullptr);

    std::printf("volume %.0f %% (%.1f dB)%s; volume by the %s, mute by the %s\n", level, decibels, muted ? ", muted" : "",
                hardware & ENDPOINT_HARDWARE_SUPPORT_VOLUME ? "driver" : "software of Windows",
                hardware & ENDPOINT_HARDWARE_SUPPORT_MUTE ? "driver" : "software of Windows");
    std::printf("the player waited %.0f ms at worst and found nothing left %zu times\n", 1000 * player.worst_pause, player.starved.size());

    const auto& x = recording.samples;
    const auto start = static_cast<size_t>(std::find_if(x.begin(), x.end(), [](float s) { return std::abs(s) > 0.01f; }) - x.begin());
    const size_t from = start + 4800;
    if (from + 1 >= x.size()) Fail("the tone was not recorded");
    // Less is there if the computer slept meanwhile.
    const size_t to = std::min(x.size() - 1, start + static_cast<size_t>((seconds - 0.1) * recording.rate));
    double power = 0;
    float peak = 0;
    for (size_t i = from; i < to; ++i) {
        power += static_cast<double>(x[i]) * x[i];
        peak = std::max(peak, std::abs(x[i]));
    }
    const double loud = std::sqrt(2 * power / static_cast<double>(to - from));
    std::printf("%zu samples at %.0f Hz (%.1f by the clock), level %.4f, peak %.4f, gaps reported %zu\n", x.size(), recording.rate,
                recording.RealRate(), loud, peak, recording.gaps.size());

    const std::vector<Break> breaks = FindBreaks(recording, from, to, 0.002);
    for (size_t i = 0; i < breaks.size() && i < 20; ++i) {
        const Break& b = breaks[i];
        const auto* stall = Around(stalls, b.when - 0.1, b.when + 0.1, [](const Watch::Stall& s) { return s.when; });
        std::printf("broken at %.3f s, %.1f ms of silence; around it the player was %s, the recorder %s, the machine %s\n",
                    static_cast<double>(b.at) / recording.rate, 1000 * b.silent, Any(player.starved, b.when - 0.1, b.when + 0.1) ? "late" : "in time",
                    Any(recording.gaps, b.when - 0.1, b.when + 0.1) ? "late" : "in time", stall ? "stood still" : "kept up");
    }
    std::printf("%zu breaks in the tone\n", breaks.size());

    std::vector<double> delays;
    // The recorder ends before the player does.
    for (size_t i = 0; i < recording.clicks.size() && i < player.clicks.size(); ++i) {
        delays.push_back(1000 * (recording.clicks[i] - player.clicks[i]));
    }
    std::sort(delays.begin(), delays.end());
    if (!delays.empty()) {
        std::printf("%zu clicks: %.1f ms in the middle, %.1f to %.1f ms\n", delays.size(), delays[delays.size() / 2], delays.front(), delays.back());
    }
    std::fflush(stdout);
    if (std::abs(loud - kAmplitude) > 0.005) Fail("another loudness");
    if (!breaks.empty()) Fail("the tone is not whole");
    if (delays.size() < 20) Fail("too few clicks arrived", static_cast<long>(delays.size()));
    return 0;
}

// --- Volume and mute ---

// The part of the topology in front of the speaker that has the interface T.
template <class T>
T* Control(IMMDevice* device) {
    IDeviceTopology* topology = Open<IDeviceTopology>(device);
    IConnector* connector = nullptr;
    IConnector* other = nullptr;
    IPart* part = nullptr;
    Ok(topology->GetConnector(0, &connector), "connector");
    Ok(connector->GetConnectedTo(&other), "other connector");
    Ok(other->QueryInterface(IID_PPV_ARGS(&part)), "part");
    for (;;) {
        T* control = nullptr;
        if (SUCCEEDED(part->Activate(CLSCTX_ALL, __uuidof(T), reinterpret_cast<void**>(&control)))) return control;
        IPartsList* before = nullptr;
        Ok(part->EnumPartsIncoming(&before), "the driver has no such control");
        Ok(before->GetPart(0, &part), "part");
    }
}

bool Within(double seconds, bool (*reached)(IAudioEndpointVolume*), IAudioEndpointVolume* volume) {
    const double until = Now() + seconds;
    while (Now() < until) {
        if (reached(volume)) return true;
        Sleep(10);
    }
    return false;
}

// Changes both as a driver with buttons of its own would, behind the back of the endpoint volume, which can only
// know it from the event.
int Controls() {
    IMMDevice* device = OurSpeaker();
    IAudioEndpointVolume* volume = Open<IAudioEndpointVolume>(device);
    IAudioVolumeLevel* level = Control<IAudioVolumeLevel>(device);
    IAudioMute* mute = Control<IAudioMute>(device);
    float lowest = 0, highest = 0, step = 0;
    UINT channels = 0;
    Ok(level->GetChannelCount(&channels), "channels");
    Ok(level->GetLevelRange(0, &lowest, &highest, &step), "range");
    std::printf("%u channels, %.1f to %.1f dB in steps of %.1f dB\n", channels, lowest, highest, step);
    if (channels != 2 || lowest != -96 || highest != 0 || step != 0.5f) Fail("another range");
    float old_level = 0;
    BOOL old_mute = FALSE;
    Ok(volume->GetMasterVolumeLevelScalar(&old_level), "volume");
    Ok(volume->GetMute(&old_mute), "mute");
    volume->SetMasterVolumeLevel(0, nullptr);
    volume->SetMute(FALSE, nullptr);

    Ok(level->SetLevel(0, -20, nullptr), "left");
    Ok(level->SetLevel(1, -30.2f, nullptr), "right");
    float left = 0, right = 0;
    level->GetLevel(0, &left);
    level->GetLevel(1, &right);
    std::printf("asked for -20.0 and -30.2 dB, the driver remembers %.1f and %.1f dB\n", left, right);
    const bool heard_level = Within(2, [](IAudioEndpointVolume* v) {
        float l = 0, r = 0;
        v->GetChannelVolumeLevel(0, &l);
        v->GetChannelVolumeLevel(1, &r);
        return std::abs(l + 20) < 0.3f && std::abs(r + 30) < 0.3f;
    }, volume);
    Ok(mute->SetMute(TRUE, nullptr), "mute");
    const bool heard_mute = Within(2, [](IAudioEndpointVolume* v) {
        BOOL muted = FALSE;
        v->GetMute(&muted);
        return muted != FALSE;
    }, volume);
    volume->SetMasterVolumeLevelScalar(old_level, nullptr);
    volume->SetMute(old_mute, nullptr);
    std::printf("Windows heard of the new volume: %s, of the mute: %s\n", heard_level ? "yes" : "no", heard_mute ? "yes" : "no");
    if (std::abs(left + 20) > 0.01f || std::abs(right + 30) > 0.01f) Fail("another volume");
    if (!heard_level || !heard_mute) Fail("the events do not arrive");
    return 0;
}

int Exclusive() {
    IAudioClient* client = Open<IAudioClient>(OurSpeaker());
    WAVEFORMATEXTENSIBLE format{};
    format.Format = {WAVE_FORMAT_EXTENSIBLE, 2, 48000, 192000, 4, 16, 22};
    format.Samples.wValidBitsPerSample = 16;
    format.dwChannelMask = KSAUDIO_SPEAKER_STEREO;
    format.SubFormat = KSDATAFORMAT_SUBTYPE_PCM;
    const HRESULT got = client->Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, 0, 1'000'000, 0, &format.Format, nullptr);
    std::printf("exclusive playback: 0x%08lX\n", static_cast<unsigned long>(got));
    if (got != AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED) Fail("it is not refused for the setting", got);
    return 0;
}

// --- Without the audio engine ---

HANDLE OpenDriver() {
    const GUID category = KSCATEGORY_RENDER;
    HDEVINFO devices = SetupDiGetClassDevsW(&category, nullptr, nullptr, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
    SP_DEVICE_INTERFACE_DATA found{sizeof(found)};
    HANDLE driver = INVALID_HANDLE_VALUE;
    for (DWORD i = 0; SetupDiEnumDeviceInterfaces(devices, nullptr, &category, i, &found); ++i) {
        DWORD size = 0;
        SetupDiGetDeviceInterfaceDetailW(devices, &found, nullptr, 0, &size, nullptr);
        std::vector<BYTE> memory(size);
        auto* detail = reinterpret_cast<SP_DEVICE_INTERFACE_DETAIL_DATA_W*>(memory.data());
        detail->cbSize = sizeof(*detail);
        SP_DEVINFO_DATA device{sizeof(device)};
        if (!SetupDiGetDeviceInterfaceDetailW(devices, &found, detail, size, nullptr, &device)) continue;
        wchar_t id[256] = {};
        SetupDiGetDeviceRegistryPropertyW(devices, &device, SPDRP_HARDWAREID, nullptr, reinterpret_cast<BYTE*>(id),
                                          sizeof(id) - sizeof(wchar_t), nullptr);
        if (_wcsicmp(id, L"ROOT\\SoundStudioSpeaker") != 0) continue;
        driver = CreateFileW(detail->DevicePath, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                             OPEN_EXISTING, 0, nullptr);
        break;
    }
    SetupDiDestroyDeviceInfoList(devices);
    if (driver == INVALID_HANDLE_VALUE) Fail("the driver cannot be opened", static_cast<long>(GetLastError()));
    return driver;
}

// Any program may ask for a buffer of any size. The driver chooses; a huge one must neither take the memory of the
// computer nor be written past its end.
int Buffers() {
    int wrong = 0;
    // 32 bits with 32 valid ones is not a format of the driver.
    const struct { WORD bits, valid; bool known; } kinds[] = {{16, 16, true}, {32, 24, true}, {32, 32, false}, {24, 24, false}};
    for (const auto& kind : kinds) {
        struct {
            KSPIN_CONNECT connect;
            KSDATAFORMAT_WAVEFORMATEXTENSIBLE format;
        } pin{};
        pin.connect.Interface = {KSINTERFACESETID_Standard, KSINTERFACE_STANDARD_LOOPED_STREAMING, 0};
        pin.connect.Medium = {KSMEDIUMSETID_Standard, KSMEDIUM_TYPE_ANYINSTANCE, 0};
        pin.connect.PinId = 0;
        pin.connect.Priority = {KSPRIORITY_NORMAL, 1};
        const auto frame = static_cast<WORD>(2 * kind.bits / 8);
        pin.format.DataFormat.FormatSize = sizeof(pin.format);
        pin.format.DataFormat.SampleSize = frame;
        pin.format.DataFormat.MajorFormat = KSDATAFORMAT_TYPE_AUDIO;
        pin.format.DataFormat.SubFormat = KSDATAFORMAT_SUBTYPE_PCM;
        pin.format.DataFormat.Specifier = KSDATAFORMAT_SPECIFIER_WAVEFORMATEX;
        pin.format.WaveFormatExt.Format = {WAVE_FORMAT_EXTENSIBLE, 2, 48000, 48000ul * frame, frame, kind.bits, 22};
        pin.format.WaveFormatExt.Samples.wValidBitsPerSample = kind.valid;
        pin.format.WaveFormatExt.dwChannelMask = KSAUDIO_SPEAKER_STEREO;
        pin.format.WaveFormatExt.SubFormat = KSDATAFORMAT_SUBTYPE_PCM;
        for (const ULONG size : {0ul, 1ul, 4ul, 8ul, 1920ul, 4095ul, 196'608ul, 196'609ul, 1ul << 24, 1ul << 30, 0x7FFF'FFFFul,
                                 0xC000'0000ul, 0xFFFF'E000ul, 0xFFFF'EFFEul, 0xFFFF'FFFFul}) {
            HANDLE driver = OpenDriver();
            HANDLE stream = nullptr;
            const DWORD error = KsCreatePin(driver, &pin.connect, GENERIC_WRITE, &stream);
            if ((error == ERROR_SUCCESS) != kind.known) {
                std::printf("%u bits in %u: ", kind.valid, kind.bits);
                Fail(kind.known ? "no stream" : "it was taken", static_cast<long>(error));
            }
            if (!kind.known) {
                std::printf("%u bits in %u: refused (%lu)\n", kind.valid, kind.bits, error);
                CloseHandle(driver);
                break;
            }
            KSRTAUDIO_BUFFER_PROPERTY property{};
            property.Property.Set = KSPROPSETID_RtAudio;
            property.Property.Id = KSPROPERTY_RTAUDIO_BUFFER;
            property.Property.Flags = KSPROPERTY_TYPE_GET;
            property.RequestedBufferSize = size;
            KSRTAUDIO_BUFFER buffer{};
            DWORD returned = 0;
            const BOOL done = DeviceIoControl(stream, IOCTL_KS_PROPERTY, &property, sizeof(property), &buffer, sizeof(buffer), &returned, nullptr);
            std::printf("%u bits in %u, asked for %10lu bytes: ", kind.valid, kind.bits, size);
            if (done) std::printf("got %lu\n", buffer.ActualBufferSize);
            else std::printf("refused (%lu)\n", GetLastError());
            std::fflush(stdout);
            if (done) {
                if (buffer.ActualBufferSize == 0 || buffer.ActualBufferSize > kMaxBuffer || buffer.ActualBufferSize % frame) ++wrong;
                // All of it is there, holds nothing of others, and can be written.
                auto* bytes = static_cast<uint8_t*>(buffer.BufferAddress);
                if (std::any_of(bytes, bytes + buffer.ActualBufferSize, [](uint8_t b) { return b != 0; })) Fail("it is not silent");
                std::fill(bytes, bytes + buffer.ActualBufferSize, static_cast<uint8_t>(0xA5));
            }
            CloseHandle(stream);
            CloseHandle(driver);
        }
    }
    if (wrong) Fail("buffers of a wrong size", wrong);
    return 0;
}

// --- With SoundStudio ---

int Through(double seconds) {
    IMMDevice* chosen = nullptr;
    Ok(Devices()->GetDefaultAudioEndpoint(eRender, eConsole, &chosen), "default speaker");
    if (!IsOurs(chosen)) Fail("our speaker is not the default");
    std::atomic<bool> end{false};
    Player player;
    std::thread playing([&] { Play(end, seconds + 60, player, chosen); });
    // SoundStudio needs a moment to settle its buffers.
    Sleep(2000);
    Watch watch;
    Pace pace_ours(chosen), pace_real(RealSpeaker());
    Recording before;
    std::thread listening([&] {
        Ok(CoInitializeEx(nullptr, COINIT_MULTITHREADED), "COM");
        before = Record(seconds, chosen);
    });
    const Recording after = Record(seconds, RealSpeaker());
    listening.join();
    const double ours = pace_ours.Stop(), real = pace_real.Stop();
    end = true;
    playing.join();
    const std::vector<Watch::Stall> stalls = watch.Stop();
    std::printf("the player found nothing left %zu times\n", player.starved.size());

    std::vector<Break> found[2];
    for (const Recording* recording : {static_cast<const Recording*>(&before), &after}) {
        const auto& x = recording->samples;
        if (x.size() < 2) Fail("nothing was recorded");
        double power = 0;
        for (const float s : x) power += static_cast<double>(s) * s;
        const double loud = std::sqrt(2 * power / static_cast<double>(x.size()));
        // SoundStudio changes the loudness and follows the clock, so only a real jump counts.
        auto& breaks = found[recording == &after];
        breaks = FindBreaks(*recording, 1, x.size() - 1, 0.02 * loud);
        std::printf("%s SoundStudio: %.1f s at %.1f Hz by the clock, level %.4f, gaps reported %zu, %zu breaks\n",
                    recording == &after ? "after " : "before", static_cast<double>(x.size()) / recording->rate, recording->RealRate(), loud,
                    recording->gaps.size(), breaks.size());
        if (loud < 0.001) Fail(recording == &after ? "the real speaker is silent" : "our speaker is silent");
    }
    // SoundStudio plays at most 0.5 % faster or slower to follow a speaker. Beyond that the sound piles up, and it
    // has to jump, which leaves no silence. No real sound card is that far off, but an emulated one can be.
    const bool cannot_follow = std::abs(real / ours - 1) > 0.005;
    std::printf("our speaker plays at %.1f Hz, the real one at %.1f Hz%s\n", ours, real, cannot_follow ? ": too far apart for SoundStudio" : "");
    // With this many pauses there is one near every break, whether it caused it or not.
    const bool busy = static_cast<double>(stalls.size()) * 0.3 > 0.2 * seconds;
    unsigned unexplained = 0, unclear = 0;
    for (const Break& b : found[1]) {
        // What SoundStudio got is heard up to a quarter of a second later.
        const Break* input = Around(found[0], b.when - 0.25, b.when + 0.05, [](const Break& one) { return one.when; });
        const auto* stall = Around(stalls, b.when - 0.25, b.when + 0.05, [](const Watch::Stall& s) { return s.when; });
        const bool recorder = Any(after.gaps, b.when - 0.05, b.when + 0.05);
        // A late recorder loses sound, but does not hear silence.
        const bool jump = b.silent == 0;
        const char* cause = input                   ? "it was broken before SoundStudio"
                            : jump && cannot_follow ? "a jump, since the real speaker runs too fast or slow"
                            : jump && recorder      ? "the recorder of the test was late"
                            : busy                  ? "cannot be told, the machine stands still all the time"
                            : stall                 ? "the machine stood still"
                                                    : "";
        if (!*cause) ++unexplained;
        if (busy && !input && !(jump && (cannot_follow || recorder))) ++unclear;
        std::printf("broken at %.3f s, %.1f ms of silence: %s", static_cast<double>(b.at) / after.rate, 1000 * b.silent,
                    *cause ? cause : "NOT the test machine, so SoundStudio or the real speaker");
        if (stall) std::printf(" (a pause of %.0f ms)", 1000 * stall->pause);
        std::printf("\n");
    }
    std::printf("%zu breaks in the tone, %u of them not of the test machine, %u cannot be told\n", found[1].size(), unexplained, unclear);
    if (unclear) Fail("the machine is too busy for an answer");
    if (unexplained) Fail("the tone is not whole");
    return 0;
}

// Undocumented, but what the settings of Windows use. Only the one call matters here.
struct __declspec(uuid("f8679f50-850a-41cf-9c72-430f290290c8")) IPolicyConfig : IUnknown {
    virtual HRESULT STDMETHODCALLTYPE Unused1() = 0;
    virtual HRESULT STDMETHODCALLTYPE Unused2() = 0;
    virtual HRESULT STDMETHODCALLTYPE Unused3() = 0;
    virtual HRESULT STDMETHODCALLTYPE Unused4() = 0;
    virtual HRESULT STDMETHODCALLTYPE Unused5() = 0;
    virtual HRESULT STDMETHODCALLTYPE Unused6() = 0;
    virtual HRESULT STDMETHODCALLTYPE Unused7() = 0;
    virtual HRESULT STDMETHODCALLTYPE Unused8() = 0;
    virtual HRESULT STDMETHODCALLTYPE Unused9() = 0;
    virtual HRESULT STDMETHODCALLTYPE Unused10() = 0;
    virtual HRESULT STDMETHODCALLTYPE SetDefaultEndpoint(const wchar_t* id, ERole role) = 0;
};

int Choose(IMMDevice* device) {
    constexpr CLSID kPolicy = {0x870AF99C, 0x171D, 0x4F9E, {0xAF, 0x0D, 0xE6, 0x3D, 0xF4, 0x0C, 0x2B, 0xC9}};
    IPolicyConfig* policy = nullptr;
    Ok(CoCreateInstance(kPolicy, nullptr, CLSCTX_ALL, IID_PPV_ARGS(&policy)), "policy");
    wchar_t* id = nullptr;
    Ok(device->GetId(&id), "id");
    for (const ERole role : {eConsole, eMultimedia, eCommunications}) Ok(policy->SetDefaultEndpoint(id, role), "default");
    return 0;
}

// How loud the tone is in the recording.
double LevelOf(double hertz, const Recording& recording, size_t from, size_t to) {
    double s = 0, c = 0;
    for (size_t i = from; i < to; ++i) {
        const double turn = 2 * kPi * hertz * static_cast<double>(i) / recording.rate;
        s += recording.samples[i] * std::sin(turn);
        c += recording.samples[i] * std::cos(turn);
    }
    return 2 * std::sqrt(s * s + c * c) / static_cast<double>(to - from);
}

constexpr double kOtherHertz = 440;
constexpr float kQuiet = 0.25f;  // both together stay below what the limiter of Windows touches

int PlayOther(double seconds) {
    std::atomic<bool> end{false};
    Player player;
    std::thread playing([&] { Play(end, seconds + 60, player, OurSpeaker(), kOtherHertz, kQuiet); });
    Sleep(static_cast<DWORD>(1000 * seconds));
    end = true;
    playing.join();
    return 0;
}

int Mixed(double seconds) {
    char self[MAX_PATH] = {};
    GetModuleFileNameA(nullptr, self, MAX_PATH);
    std::string command = "\"" + std::string(self) + "\" other " + std::to_string(seconds + 4);
    STARTUPINFOA startup{};
    startup.cb = sizeof(startup);
    PROCESS_INFORMATION other{};
    if (!CreateProcessA(nullptr, command.data(), nullptr, nullptr, FALSE, 0, nullptr, nullptr, &startup, &other)) Fail("the other program", GetLastError());
    std::atomic<bool> end{false};
    Player player;
    std::thread playing([&] { Play(end, seconds + 60, player, OurSpeaker(), kHertz, kQuiet); });
    Sleep(2000);
    const Recording recording = Record(seconds, OurSpeaker());
    end = true;
    playing.join();
    WaitForSingleObject(other.hProcess, 10'000);
    const auto& x = recording.samples;
    // Each tone obeys the rule of FindBreaks, and what is left after the one is left to the other.
    const double turn = 2 * std::cos(2 * kPi * kHertz / recording.rate), turn_other = 2 * std::cos(2 * kPi * kOtherHertz / recording.rate);
    const size_t from = 4800, to = (x.size() / 4800 - 1) * 4800;
    if (x.size() < 14400) Fail("nothing was recorded");
    unsigned breaks = 0;
    const auto rest = [&](size_t i) { return x[i + 1] - turn * x[i] + x[i - 1]; };
    for (size_t i = from; i < to; ++i) {
        if (std::abs(rest(i + 1) - turn_other * rest(i) + rest(i - 1)) > 0.002) {
            ++breaks;
            i += static_cast<size_t>(recording.rate / 50);
        }
    }
    const double level = LevelOf(kHertz, recording, from, to), level_other = LevelOf(kOtherHertz, recording, from, to);
    std::printf("two programs: %.4f at %.0f Hz and %.4f at %.0f Hz, %u breaks, the player found nothing left %zu times\n", level, kHertz, level_other,
                kOtherHertz, breaks, player.starved.size());
    if (std::abs(level - kQuiet) > 0.003 || std::abs(level_other - kQuiet) > 0.003) Fail("another loudness");
    if (breaks) Fail("the tones are not whole");
    return 0;
}

int Cycle(int times) {
    for (int i = 0; i < times; ++i) {
        std::atomic<bool> end{false};
        Player player;
        std::thread playing([&] { Play(end, 1, player, OurSpeaker()); });
        const Recording recording = Record(0.1 + 0.01 * (i % 7), OurSpeaker());
        end = true;
        playing.join();
        if (recording.samples.empty()) Fail("nothing was recorded");
    }
    std::printf("%d times opened and closed\n", times);
    return 0;
}

}  // namespace

int main(int argc, char** argv) {
    Ok(CoInitializeEx(nullptr, COINIT_MULTITHREADED), "COM");
    const std::string what = argc > 1 ? argv[1] : "";
    const double a = argc > 2 ? std::atof(argv[2]) : 0;
    if (what == "list") return List();
    if (what == "loopback" && a >= 1) {
        const bool mute = argc > 3 && std::string(argv[argc - 1]) == "mute";
        const bool real = argc > 3 && std::string(argv[3]) == "real";
        const bool shortest = real && argc > 4 && std::string(argv[4]) == "short";
        const double level = argc > 3 && !real && std::string(argv[3]) != "mute" ? std::atof(argv[3]) : 100;
        return Loopback(a, level, mute, real ? RealSpeaker() : OurSpeaker(), shortest);
    }
    if (what == "controls") return Controls();
    if (what == "exclusive") return Exclusive();
    if (what == "buffers") return Buffers();
    if (what == "cycle" && a >= 1) return Cycle(static_cast<int>(a));
    if (what == "mixed" && a >= 1) return Mixed(a);
    if (what == "other" && a >= 1) return PlayOther(a);  // started by "mixed"
    if (what == "through" && a >= 1) return Through(a);
    if (what == "choose" && argc == 3) return Choose(std::string(argv[2]) == "own" ? OurSpeaker() : RealSpeaker());
    std::puts("list | loopback <seconds> [level %] [mute | real [short]] | mixed <seconds> | controls | exclusive | buffers | cycle <times> | through <seconds> | choose own|real");
    return 2;
}
