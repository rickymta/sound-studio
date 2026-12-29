// A speaker that is only software: it throws the sound away, and SoundStudio records it with the loopback of Windows.
//
// Portions Copyright (c) Microsoft Corporation, from the "Simple Audio Sample Device Driver"; see LICENSE.
//
// PortCls does most of the work. This driver gives it two filters, "wave" with the stream and "topology" with
// the speaker itself, its volume and its mute. Nobody reads what Windows writes into the buffer, and how far the
// sound has played is only a question of the clock. So it needs no timer, thread or interrupt.

#define PUT_GUIDS_HERE
#include <initguid.h>
#include <portcls.h>
#include <stdunk.h>
#include <ksdebug.h>

// Names the speaker; the text is in the INF.
// {3D52A9F9-B1FD-4520-9085-2499B93F8C8D}
DEFINE_GUID(PINNAME_SoundStudioSpeaker, 0x3D52A9F9, 0xB1FD, 0x4520, 0x90, 0x85, 0x24, 0x99, 0xB9, 0x3F, 0x8C, 0x8D);

namespace {

constexpr ULONG kTag = 'kpSS';
constexpr ULONG kRate = 48000;
constexpr ULONG kChannels = 2;
// One second of 16 bits, half of one of 32, in whole pages. Any program may ask for a buffer.
constexpr ULONG kMaxBuffer = 48 * PAGE_SIZE;

enum WavePin : ULONG { kWaveHost, kWaveBridge };
enum TopologyPin : ULONG { kTopologyBridge, kSpeaker };
enum TopologyNode : ULONG { kVolume, kMute, kNodes };

}  // namespace

// Everything here is used with a lock held, so nothing may be paged out.
enum class Memory { kNonPaged };

void* __cdecl operator new(size_t size, Memory) noexcept { return ExAllocatePool2(POOL_FLAG_NON_PAGED, size, kTag); }
// The one without a size is in stdunk.lib.
void __cdecl operator delete(void* memory, size_t) noexcept {
    if (memory) ExFreePoolWithTag(memory, kTag);
}
void __cdecl operator delete(void* memory, Memory) noexcept {
    if (memory) ExFreePoolWithTag(memory, kTag);
}

// ---------------------------------------------------------------------------------------------
// The filter "wave".

namespace {

KSDATARANGE_AUDIO g_HostRange16 = {
    {
        sizeof(KSDATARANGE_AUDIO),
        0,
        0,
        0,
        STATICGUIDOF(KSDATAFORMAT_TYPE_AUDIO),
        STATICGUIDOF(KSDATAFORMAT_SUBTYPE_PCM),
        STATICGUIDOF(KSDATAFORMAT_SPECIFIER_WAVEFORMATEX),
    },
    kChannels,
    16,
    16,
    kRate,
    kRate,
};
// 24 bits in 32.
KSDATARANGE_AUDIO g_HostRange24 = {
    {
        sizeof(KSDATARANGE_AUDIO),
        0,
        0,
        0,
        STATICGUIDOF(KSDATAFORMAT_TYPE_AUDIO),
        STATICGUIDOF(KSDATAFORMAT_SUBTYPE_PCM),
        STATICGUIDOF(KSDATAFORMAT_SPECIFIER_WAVEFORMATEX),
    },
    kChannels,
    32,
    32,
    kRate,
    kRate,
};
KSDATARANGE g_BridgeRange = {
    sizeof(KSDATARANGE),
    0,
    0,
    0,
    STATICGUIDOF(KSDATAFORMAT_TYPE_AUDIO),
    STATICGUIDOF(KSDATAFORMAT_SUBTYPE_ANALOG),
    STATICGUIDOF(KSDATAFORMAT_SPECIFIER_NONE),
};
PKSDATARANGE g_HostRanges[] = {&g_HostRange24.DataRange, &g_HostRange16.DataRange};
PKSDATARANGE g_BridgeRanges[] = {&g_BridgeRange};

const PCPIN_DESCRIPTOR g_WavePins[] = {
    // kWaveHost
    {1, 1, 0, nullptr,
     {0, nullptr, 0, nullptr, ARRAYSIZE(g_HostRanges), g_HostRanges, KSPIN_DATAFLOW_IN, KSPIN_COMMUNICATION_SINK,
      &KSCATEGORY_AUDIO, nullptr, {0}}},
    // kWaveBridge
    {0, 0, 0, nullptr,
     {0, nullptr, 0, nullptr, ARRAYSIZE(g_BridgeRanges), g_BridgeRanges, KSPIN_DATAFLOW_OUT, KSPIN_COMMUNICATION_NONE,
      &KSCATEGORY_AUDIO, nullptr, {0}}},
};
const PCNODE_DESCRIPTOR g_WaveNodes[] = {{0, nullptr, &KSNODETYPE_DAC, nullptr}};
// Of a node, pin 1 is where the sound goes in and pin 0 where it comes out.
const PCCONNECTION_DESCRIPTOR g_WaveConnections[] = {
    {PCFILTER_NODE, kWaveHost, 0, 1},
    {0, 0, PCFILTER_NODE, kWaveBridge},
};
PCFILTER_DESCRIPTOR g_WaveFilter = {
    0,
    nullptr,
    sizeof(PCPIN_DESCRIPTOR),
    ARRAYSIZE(g_WavePins),
    g_WavePins,
    sizeof(PCNODE_DESCRIPTOR),
    ARRAYSIZE(g_WaveNodes),
    g_WaveNodes,
    ARRAYSIZE(g_WaveConnections),
    g_WaveConnections,
    0,
    nullptr,
};

// The bytes of a frame, or 0 if the driver does not know the format. Windows changes other ones for each program.
ULONG FrameBytes(const KSDATAFORMAT* format) {
    if (format->FormatSize < sizeof(KSDATAFORMAT_WAVEFORMATEX) ||
        !IsEqualGUIDAligned(format->MajorFormat, KSDATAFORMAT_TYPE_AUDIO) ||
        !IsEqualGUIDAligned(format->SubFormat, KSDATAFORMAT_SUBTYPE_PCM) ||
        !IsEqualGUIDAligned(format->Specifier, KSDATAFORMAT_SPECIFIER_WAVEFORMATEX)) {
        return 0;
    }
    const WAVEFORMATEX& wave = reinterpret_cast<const KSDATAFORMAT_WAVEFORMATEX*>(format)->WaveFormatEx;
    ULONG valid = wave.wBitsPerSample;
    if (wave.wFormatTag == WAVE_FORMAT_EXTENSIBLE) {
        if (format->FormatSize < sizeof(KSDATAFORMAT_WAVEFORMATEXTENSIBLE) ||
            wave.cbSize < sizeof(WAVEFORMATEXTENSIBLE) - sizeof(WAVEFORMATEX)) {
            return 0;
        }
        const WAVEFORMATEXTENSIBLE& more =
            reinterpret_cast<const KSDATAFORMAT_WAVEFORMATEXTENSIBLE*>(format)->WaveFormatExt;
        if (!IsEqualGUIDAligned(more.SubFormat, KSDATAFORMAT_SUBTYPE_PCM)) return 0;
        valid = more.Samples.wValidBitsPerSample;
    } else if (wave.wFormatTag != WAVE_FORMAT_PCM) {
        return 0;
    }
    const bool known = (wave.wBitsPerSample == 16 && valid == 16) || (wave.wBitsPerSample == 32 && valid == 24);
    const ULONG frame = kChannels * wave.wBitsPerSample / 8;
    return known && wave.nChannels == kChannels && wave.nSamplesPerSec == kRate && wave.nBlockAlign == frame ? frame : 0;
}

}  // namespace

class WaveMiniport : public IMiniportWaveRT, public CUnknown {
public:
    DECLARE_STD_UNKNOWN();
    explicit WaveMiniport(PUNKNOWN outer) : CUnknown(outer) {}
    ~WaveMiniport() {}
    IMP_IMiniportWaveRT;
};

// One playback. The audio engine of Windows makes one for all programs together.
class WaveStream : public IMiniportWaveRTStream, public CUnknown {
public:
    DECLARE_STD_UNKNOWN();
    WaveStream(PUNKNOWN outer, PPORTWAVERTSTREAM port, ULONG frame_bytes)
        : CUnknown(outer), port_(port), frame_bytes_(frame_bytes), frames_(0), state_(KSSTATE_STOP), began_(0), before_(0) {
        KeInitializeSpinLock(&lock_);
    }
    ~WaveStream() {}
    IMP_IMiniportWaveRTStream;

private:
    // Frames played since the stream was stopped. The lock is held.
    ULONGLONG Played() const;

    // Not counted: PortCls keeps it for as long as the stream lives.
    PPORTWAVERTSTREAM const port_;
    const ULONG frame_bytes_;
    // For all that follows.
    KSPIN_LOCK lock_;
    ULONG frames_;
    KSSTATE state_;
    // Performance counter when it last began to run, and the frames played before.
    LONGLONG began_;
    ULONGLONG before_;
};

ULONGLONG WaveStream::Played() const {
    if (state_ != KSSTATE_RUN) return before_;
    LARGE_INTEGER frequency;
    const ULONGLONG ticks = static_cast<ULONGLONG>(KeQueryPerformanceCounter(&frequency).QuadPart - began_);
    const ULONGLONG second = static_cast<ULONGLONG>(frequency.QuadPart);
    return before_ + ticks / second * kRate + ticks % second * kRate / second;
}

STDMETHODIMP WaveStream::NonDelegatingQueryInterface(_In_ REFIID wanted, _COM_Outptr_ PVOID* object) {
    if (IsEqualGUIDAligned(wanted, IID_IUnknown) || IsEqualGUIDAligned(wanted, IID_IMiniportWaveRTStream)) {
        *object = static_cast<PMINIPORTWAVERTSTREAM>(this);
        AddRef();
        return STATUS_SUCCESS;
    }
    *object = nullptr;
    return STATUS_INVALID_PARAMETER;
}

// The position is counted in frames of the size it began with.
STDMETHODIMP_(NTSTATUS) WaveStream::SetFormat(PKSDATAFORMAT format) {
    return FrameBytes(format) == frame_bytes_ ? STATUS_SUCCESS : STATUS_NOT_SUPPORTED;
}

STDMETHODIMP_(NTSTATUS) WaveStream::SetState(KSSTATE state) {
    KLOCK_QUEUE_HANDLE locked;
    KeAcquireInStackQueuedSpinLock(&lock_, &locked);
    if (state != state_) {
        before_ = state == KSSTATE_STOP ? 0 : Played();
        began_ = KeQueryPerformanceCounter(nullptr).QuadPart;
        state_ = state;
    }
    KeReleaseInStackQueuedSpinLock(&locked);
    return STATUS_SUCCESS;
}

STDMETHODIMP_(NTSTATUS) WaveStream::GetPosition(PKSAUDIO_POSITION position) {
    KLOCK_QUEUE_HANDLE locked;
    KeAcquireInStackQueuedSpinLock(&lock_, &locked);
    position->PlayOffset = position->WriteOffset = frames_ ? Played() % frames_ * frame_bytes_ : 0;
    KeReleaseInStackQueuedSpinLock(&locked);
    return STATUS_SUCCESS;
}

STDMETHODIMP_(NTSTATUS) WaveStream::AllocateAudioBuffer(ULONG size, PMDL* mdl, ULONG* actual, ULONG* offset,
                                                        MEMORY_CACHING_TYPE* cache) {
    size = min(size, kMaxBuffer);
    size -= size % frame_bytes_;
    if (size == 0) return STATUS_INVALID_PARAMETER;
    PHYSICAL_ADDRESS highest;
    highest.QuadPart = MAXULONG;
    PMDL pages = port_->AllocatePagesForMdl(highest, size);
    if (!pages) return STATUS_INSUFFICIENT_RESOURCES;
    // Windows may give fewer pages than it was asked for.
    PVOID memory = MmGetMdlByteCount(pages) < size ? nullptr : port_->MapAllocatedPages(pages, MmCached);
    if (!memory) {
        port_->FreePagesFromMdl(pages);
        return STATUS_INSUFFICIENT_RESOURCES;
    }
    // Only for this: a program sees the pages, and must not see what was in them before.
    RtlZeroMemory(memory, size);
    port_->UnmapAllocatedPages(memory, pages);
    KLOCK_QUEUE_HANDLE locked;
    KeAcquireInStackQueuedSpinLock(&lock_, &locked);
    frames_ = size / frame_bytes_;
    KeReleaseInStackQueuedSpinLock(&locked);
    *mdl = pages;
    *actual = size;
    *offset = 0;
    *cache = MmCached;
    return STATUS_SUCCESS;
}

STDMETHODIMP_(VOID) WaveStream::FreeAudioBuffer(PMDL mdl, ULONG) {
    KLOCK_QUEUE_HANDLE locked;
    KeAcquireInStackQueuedSpinLock(&lock_, &locked);
    frames_ = 0;
    KeReleaseInStackQueuedSpinLock(&locked);
    if (mdl) port_->FreePagesFromMdl(mdl);
}

STDMETHODIMP_(VOID) WaveStream::GetHWLatency(KSRTAUDIO_HWLATENCY* latency) { *latency = {}; }

// There are no registers: Windows asks with GetPosition.
STDMETHODIMP_(NTSTATUS) WaveStream::GetPositionRegister(KSRTAUDIO_HWREGISTER*) { return STATUS_NOT_IMPLEMENTED; }
STDMETHODIMP_(NTSTATUS) WaveStream::GetClockRegister(KSRTAUDIO_HWREGISTER*) { return STATUS_NOT_IMPLEMENTED; }

STDMETHODIMP WaveMiniport::NonDelegatingQueryInterface(_In_ REFIID wanted, _COM_Outptr_ PVOID* object) {
    if (IsEqualGUIDAligned(wanted, IID_IUnknown) || IsEqualGUIDAligned(wanted, IID_IMiniport) ||
        IsEqualGUIDAligned(wanted, IID_IMiniportWaveRT)) {
        *object = static_cast<PMINIPORTWAVERT>(this);
        AddRef();
        return STATUS_SUCCESS;
    }
    *object = nullptr;
    return STATUS_INVALID_PARAMETER;
}

STDMETHODIMP_(NTSTATUS) WaveMiniport::Init(PUNKNOWN, PRESOURCELIST, PPORTWAVERT) { return STATUS_SUCCESS; }

STDMETHODIMP_(NTSTATUS) WaveMiniport::GetDescription(PPCFILTER_DESCRIPTOR* description) {
    *description = &g_WaveFilter;
    return STATUS_SUCCESS;
}

// PortCls knows what to do with an ordinary PCM format.
STDMETHODIMP_(NTSTATUS) WaveMiniport::DataRangeIntersection(ULONG, PKSDATARANGE, PKSDATARANGE, ULONG, PVOID, PULONG) {
    return STATUS_NOT_IMPLEMENTED;
}

STDMETHODIMP_(NTSTATUS) WaveMiniport::NewStream(PMINIPORTWAVERTSTREAM* stream, PPORTWAVERTSTREAM port, ULONG pin,
                                                BOOLEAN capture, PKSDATAFORMAT format) {
    *stream = nullptr;
    if (pin != kWaveHost || capture) return STATUS_INVALID_PARAMETER;
    const ULONG frame_bytes = FrameBytes(format);
    if (!frame_bytes) return STATUS_NO_MATCH;
    WaveStream* made = new (Memory::kNonPaged) WaveStream(nullptr, port, frame_bytes);
    if (!made) return STATUS_INSUFFICIENT_RESOURCES;
    made->AddRef();
    *stream = made;
    return STATUS_SUCCESS;
}

STDMETHODIMP_(NTSTATUS) WaveMiniport::GetDeviceDescription(PDEVICE_DESCRIPTION description) {
    // Only used for the limits of the buffer.
    RtlZeroMemory(description, sizeof(*description));
    description->Master = TRUE;
    description->ScatterGather = TRUE;
    description->Dma32BitAddresses = TRUE;
    description->InterfaceType = PCIBus;
    description->MaximumLength = 0xFFFFFFFF;
    return STATUS_SUCCESS;
}

// ---------------------------------------------------------------------------------------------
// The filter "topology": the speaker that Windows shows, with its volume and mute. Both are only remembered.
// Without them Windows would make the sound itself quieter, and SoundStudio, which moves the volume of this
// speaker to the real one, would do it a second time.

NTSTATUS ControlProperty(PPCPROPERTY_REQUEST request);
NTSTATUS ControlEvent(PPCEVENT_REQUEST request);

namespace {

const PCPIN_DESCRIPTOR g_TopologyPins[] = {
    // kTopologyBridge
    {0, 0, 0, nullptr,
     {0, nullptr, 0, nullptr, ARRAYSIZE(g_BridgeRanges), g_BridgeRanges, KSPIN_DATAFLOW_IN, KSPIN_COMMUNICATION_NONE,
      &KSCATEGORY_AUDIO, nullptr, {0}}},
    // kSpeaker
    {0, 0, 0, nullptr,
     {0, nullptr, 0, nullptr, ARRAYSIZE(g_BridgeRanges), g_BridgeRanges, KSPIN_DATAFLOW_OUT, KSPIN_COMMUNICATION_NONE,
      &KSNODETYPE_SPEAKER, &PINNAME_SoundStudioSpeaker, {0}}},
};

constexpr ULONG kControlVerbs = KSPROPERTY_TYPE_GET | KSPROPERTY_TYPE_SET | KSPROPERTY_TYPE_BASICSUPPORT;
const PCPROPERTY_ITEM g_VolumeProperties[] = {
    {&KSPROPSETID_Audio, KSPROPERTY_AUDIO_VOLUMELEVEL, kControlVerbs, ControlProperty},
};
const PCPROPERTY_ITEM g_MuteProperties[] = {
    {&KSPROPSETID_Audio, KSPROPERTY_AUDIO_MUTE, kControlVerbs, ControlProperty},
};
const PCEVENT_ITEM g_ControlEvents[] = {
    {&KSEVENTSETID_AudioControlChange, KSEVENT_CONTROL_CHANGE, KSEVENT_TYPE_ENABLE | KSEVENT_TYPE_BASICSUPPORT,
     ControlEvent},
};
DEFINE_PCAUTOMATION_TABLE_PROP_EVENT(g_VolumeAutomation, g_VolumeProperties, g_ControlEvents);
DEFINE_PCAUTOMATION_TABLE_PROP_EVENT(g_MuteAutomation, g_MuteProperties, g_ControlEvents);

const PCNODE_DESCRIPTOR g_TopologyNodes[kNodes] = {
    {0, &g_VolumeAutomation, &KSNODETYPE_VOLUME, &KSAUDFNAME_MASTER_VOLUME},
    {0, &g_MuteAutomation, &KSNODETYPE_MUTE, &KSAUDFNAME_MASTER_MUTE},
};
const PCCONNECTION_DESCRIPTOR g_TopologyConnections[] = {
    {PCFILTER_NODE, kTopologyBridge, kVolume, 1},
    {kVolume, 0, kMute, 1},
    {kMute, 0, PCFILTER_NODE, kSpeaker},
};
PCFILTER_DESCRIPTOR g_TopologyFilter = {
    0,
    nullptr,
    sizeof(PCPIN_DESCRIPTOR),
    ARRAYSIZE(g_TopologyPins),
    g_TopologyPins,
    sizeof(PCNODE_DESCRIPTOR),
    ARRAYSIZE(g_TopologyNodes),
    g_TopologyNodes,
    ARRAYSIZE(g_TopologyConnections),
    g_TopologyConnections,
    0,
    nullptr,
};

// What a control can be set to. Volume is in 1/65536 dB.
struct ControlKind {
    ULONG type;
    LONG lowest;
    LONG highest;
    LONG step;
};
constexpr ControlKind g_Controls[kNodes] = {
    {VT_I4, -96 * 0x10000, 0, 0x8000},
    {VT_BOOL, FALSE, TRUE, 1},
};

struct ControlDescription {
    KSPROPERTY_DESCRIPTION description;
    KSPROPERTY_MEMBERSHEADER members;
    KSPROPERTY_STEPPING_LONG channels[kChannels];
};

}  // namespace

class TopologyMiniport : public IMiniportTopology, public CUnknown {
public:
    DECLARE_STD_UNKNOWN();
    explicit TopologyMiniport(PUNKNOWN outer) : CUnknown(outer), events_(nullptr), values_() {}
    ~TopologyMiniport() {}
    IMP_IMiniportTopology;

    PPORTEVENTS events() const { return events_; }
    LONG Get(ULONG node, ULONG channel) { return InterlockedCompareExchange(&values_[node][channel], 0, 0); }
    void Set(ULONG node, ULONG first, ULONG last, LONG value);

private:
    // Not counted: it is a part of the port, which holds this miniport and calls it. Counted, neither would ever end.
    PPORTEVENTS events_;
    // Loudest and not muted at first; Windows remembers what the user chose.
    volatile LONG values_[kNodes][kChannels];
};

void TopologyMiniport::Set(ULONG node, ULONG first, ULONG last, LONG value) {
    const ControlKind& kind = g_Controls[node];
    value = max(kind.lowest, min(kind.highest, value));
    // To the nearest step; there is nothing to round in a mute.
    value = kind.lowest + (value - kind.lowest + kind.step / 2) / kind.step * kind.step;
    bool changed = false;
    for (ULONG channel = first; channel <= last; ++channel) {
        if (InterlockedExchange(&values_[node][channel], value) != value) changed = true;
    }
    if (changed && events_) {
        events_->GenerateEventList(const_cast<GUID*>(&KSEVENTSETID_AudioControlChange), KSEVENT_CONTROL_CHANGE, FALSE,
                                   ULONG(-1), TRUE, node);
    }
}

STDMETHODIMP TopologyMiniport::NonDelegatingQueryInterface(_In_ REFIID wanted, _COM_Outptr_ PVOID* object) {
    if (IsEqualGUIDAligned(wanted, IID_IUnknown) || IsEqualGUIDAligned(wanted, IID_IMiniport) ||
        IsEqualGUIDAligned(wanted, IID_IMiniportTopology)) {
        *object = static_cast<PMINIPORTTOPOLOGY>(this);
        AddRef();
        return STATUS_SUCCESS;
    }
    *object = nullptr;
    return STATUS_INVALID_PARAMETER;
}

STDMETHODIMP_(NTSTATUS) TopologyMiniport::Init(PUNKNOWN, PRESOURCELIST, PPORTTOPOLOGY port) {
    const NTSTATUS status = port->QueryInterface(IID_IPortEvents, reinterpret_cast<PVOID*>(&events_));
    if (!NT_SUCCESS(status)) {
        events_ = nullptr;
        return status;
    }
    events_->Release();
    return STATUS_SUCCESS;
}

STDMETHODIMP_(NTSTATUS) TopologyMiniport::GetDescription(PPCFILTER_DESCRIPTOR* description) {
    *description = &g_TopologyFilter;
    return STATUS_SUCCESS;
}

STDMETHODIMP_(NTSTATUS) TopologyMiniport::DataRangeIntersection(ULONG, PKSDATARANGE, PKSDATARANGE, ULONG, PVOID,
                                                                PULONG) {
    return STATUS_NOT_IMPLEMENTED;
}

// Volume and mute. KS has copied the value and the instance into memory of the kernel: the program cannot change
// them any more.
NTSTATUS ControlProperty(PPCPROPERTY_REQUEST request) {
    const ULONG node = request->Node;
    if (node >= kNodes) return STATUS_INVALID_DEVICE_REQUEST;
    const ControlKind& kind = g_Controls[node];
    if (request->Verb & KSPROPERTY_TYPE_BASICSUPPORT) {
        ControlDescription all = {};
        all.description.AccessFlags = kControlVerbs;
        all.description.DescriptionSize = sizeof(all);
        all.description.PropTypeSet.Set = KSPROPTYPESETID_General;
        all.description.PropTypeSet.Id = kind.type;
        all.description.MembersListCount = 1;
        all.members.MembersFlags = KSPROPERTY_MEMBER_STEPPEDRANGES;
        all.members.MembersSize = sizeof(all.channels[0]);
        all.members.MembersCount = kChannels;
        all.members.Flags = KSPROPERTY_MEMBER_FLAG_BASICSUPPORT_MULTICHANNEL;
        for (KSPROPERTY_STEPPING_LONG& channel : all.channels) {
            channel.SteppingDelta = static_cast<ULONG>(kind.step);
            channel.Bounds.SignedMinimum = kind.lowest;
            channel.Bounds.SignedMaximum = kind.highest;
        }
        // Whoever has less room asks for the beginning only.
        const ULONG size = request->ValueSize >= sizeof(all)                 ? sizeof(all)
                           : request->ValueSize >= sizeof(all.description) ? sizeof(all.description)
                                                                           : sizeof(ULONG);
        if (request->ValueSize == 0) {
            request->ValueSize = sizeof(all);
            return STATUS_BUFFER_OVERFLOW;
        }
        if (request->ValueSize < size) return STATUS_BUFFER_TOO_SMALL;
        RtlCopyMemory(request->Value, &all, size);
        request->ValueSize = size;
        return STATUS_SUCCESS;
    }

    if (request->InstanceSize < sizeof(ULONG) || !request->Instance) return STATUS_INVALID_PARAMETER;
    const ULONG channel = *static_cast<const ULONG*>(request->Instance);
    const bool every = channel == ULONG(-1);
    if (!every && channel >= kChannels) return STATUS_INVALID_PARAMETER;
    if (request->ValueSize == 0) {
        request->ValueSize = sizeof(LONG);
        return STATUS_BUFFER_OVERFLOW;
    }
    if (request->ValueSize < sizeof(LONG)) return STATUS_BUFFER_TOO_SMALL;
    TopologyMiniport* miniport = static_cast<TopologyMiniport*>(reinterpret_cast<PMINIPORTTOPOLOGY>(request->MajorTarget));
    LONG* value = static_cast<LONG*>(request->Value);
    if (request->Verb & KSPROPERTY_TYPE_GET) {
        *value = miniport->Get(node, every ? 0 : channel);
        request->ValueSize = sizeof(LONG);
        return STATUS_SUCCESS;
    }
    if (request->Verb & KSPROPERTY_TYPE_SET) {
        miniport->Set(node, every ? 0 : channel, every ? kChannels - 1 : channel, *value);
        return STATUS_SUCCESS;
    }
    return STATUS_INVALID_DEVICE_REQUEST;
}

// PortCls keeps the list of who wants to know, and takes them off it itself.
NTSTATUS ControlEvent(PPCEVENT_REQUEST request) {
    TopologyMiniport* miniport = static_cast<TopologyMiniport*>(reinterpret_cast<PMINIPORTTOPOLOGY>(request->MajorTarget));
    switch (request->Verb) {
        case PCEVENT_VERB_SUPPORT:
        case PCEVENT_VERB_REMOVE:
            return STATUS_SUCCESS;
        case PCEVENT_VERB_ADD:
            if (!request->EventEntry || !miniport->events()) return STATUS_UNSUCCESSFUL;
            miniport->events()->AddEventToEventList(request->EventEntry);
            return STATUS_SUCCESS;
    }
    return STATUS_INVALID_PARAMETER;
}

// ---------------------------------------------------------------------------------------------
// Start-up.

namespace {

// Joins a port of PortCls and a miniport of this driver, and shows them to Windows as `name`.
NTSTATUS Install(PDEVICE_OBJECT device, PIRP irp, PRESOURCELIST resources, REFCLSID type, PUNKNOWN miniport,
                 PWSTR name, PUNKNOWN* installed) {
    PPORT port = nullptr;
    NTSTATUS status = PcNewPort(&port, type);
    if (NT_SUCCESS(status)) status = port->Init(device, irp, miniport, nullptr, resources);
    if (NT_SUCCESS(status)) status = PcRegisterSubdevice(device, name, port);
    if (NT_SUCCESS(status)) {
        *installed = port;
    } else if (port) {
        port->Release();
    }
    return status;
}

NTSTATUS StartDevice(PDEVICE_OBJECT device, PIRP irp, PRESOURCELIST resources) {
    PUNKNOWN wavePort = nullptr;
    PUNKNOWN topologyPort = nullptr;
    WaveMiniport* wave = new (Memory::kNonPaged) WaveMiniport(nullptr);
    TopologyMiniport* topology = new (Memory::kNonPaged) TopologyMiniport(nullptr);
    if (wave) wave->AddRef();
    if (topology) topology->AddRef();
    NTSTATUS status = wave && topology ? STATUS_SUCCESS : STATUS_INSUFFICIENT_RESOURCES;
    if (NT_SUCCESS(status)) {
        status = Install(device, irp, resources, CLSID_PortTopology, static_cast<PMINIPORTTOPOLOGY>(topology),
                         const_cast<PWSTR>(L"topology"), &topologyPort);
    }
    if (NT_SUCCESS(status)) {
        status = Install(device, irp, resources, CLSID_PortWaveRT, static_cast<PMINIPORTWAVERT>(wave),
                         const_cast<PWSTR>(L"wave"), &wavePort);
    }
    if (NT_SUCCESS(status)) {
        status = PcRegisterPhysicalConnection(device, wavePort, kWaveBridge, topologyPort, kTopologyBridge);
    }
    // PortCls holds what it needs.
    if (wavePort) wavePort->Release();
    if (topologyPort) topologyPort->Release();
    if (wave) wave->Release();
    if (topology) topology->Release();
    return status;
}

DRIVER_ADD_DEVICE AddDevice;
NTSTATUS AddDevice(PDRIVER_OBJECT driver, PDEVICE_OBJECT physical) {
    return PcAddAdapterDevice(driver, physical, StartDevice, 2, 0);
}

}  // namespace

extern "C" DRIVER_INITIALIZE DriverEntry;
extern "C" NTSTATUS DriverEntry(PDRIVER_OBJECT driver, PUNICODE_STRING registry) {
    return PcInitializeAdapterDriver(driver, registry, AddDevice);
}
