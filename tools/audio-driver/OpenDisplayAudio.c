// OpenDisplayAudio.c
//
// A tiny Core Audio HAL plug-in (AudioServerPlugIn) that publishes one virtual
// output device, "iPad (OpenDisplay)". Everything played to it is looped back
// (after the device's own volume/mute) to the device's input stream, where the
// OpenDisplay Mac app reads it and streams it to the iPad.
//
// Object layout:
//   1  plug-in
//   2  device            "iPad (OpenDisplay)"
//   3  input stream      (the loopback, not offered as a default input)
//   4  output stream
//   5  output volume control (master, scalar 0...1, -64...0 dB)
//   6  output mute control   (master)
//
// Format is fixed: 48 kHz, 2 channels, 32-bit float, interleaved.
// Structure follows the public AudioServerPlugIn contract (Apple's NullAudio
// sample); the code is written from scratch.

#include <CoreAudio/AudioServerPlugIn.h>
#include <CoreFoundation/CoreFoundation.h>
#include <CoreFoundation/CFPlugInCOM.h>
#include <mach/mach_time.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <math.h>

// ---------------------------------------------------------------------------
// Constants

enum {
    kObj_PlugIn       = kAudioObjectPlugInObject, // 1
    kObj_Device       = 2,
    kObj_InputStream  = 3,
    kObj_OutputStream = 4,
    kObj_Volume       = 5,
    kObj_Mute         = 6,
};

#define kDeviceName         CFSTR("iPad (OpenDisplay)")
#define kDeviceUID          CFSTR("OpenDisplayAudio_UID")
#define kDeviceModelUID     CFSTR("OpenDisplayAudio_ModelUID")
#define kManufacturerName   CFSTR("OpenDisplay")

#define kSampleRate         48000.0
#define kChannels           2u
#define kBytesPerFrame      (kChannels * (UInt32)sizeof(Float32))
#define kZeroTimeStampPeriod 16384u
#define kRingFrames         65536u               // power of two
#define kRingMask           (kRingFrames - 1u)
#define kMinDB              (-64.0f)
#define kMaxDB              (0.0f)

// ---------------------------------------------------------------------------
// State

static pthread_mutex_t gStateMutex = PTHREAD_MUTEX_INITIALIZER; // control path only, never IO
static UInt32 gIOCount = 0;                                      // guarded by gStateMutex
static AudioServerPlugInHostRef gHost = NULL;

static _Atomic uint32_t gRefCount = 0;
static _Atomic float    gVolumeScalar = 1.0f;   // 0...1, what clients see
static _Atomic float    gVolumeGain = 1.0f;     // linear gain derived from the scalar
static _Atomic uint32_t gMuted = 0;

static _Atomic uint64_t gAnchorHostTime = 0;
static _Atomic int64_t  gValidEnd = 0;          // first sample time not yet written to the ring
static double           gHostTicksPerFrame = 0.0;

// Allocated once (static storage, zero-filled, no failure path), indexed by sample time.
static float gRing[kRingFrames * kChannels];

static AudioServerPlugInDriverInterface  gDriverInterface;
static AudioServerPlugInDriverInterface* gDriverInterfacePtr = &gDriverInterface;
static AudioServerPlugInDriverRef        gDriverRef = &gDriverInterfacePtr;

// ---------------------------------------------------------------------------
// Volume curve: scalar is linear in decibels between kMinDB and kMaxDB; scalar 0 is silence.

static float ScalarToDB(float s) {
    if (s < 0.0f) s = 0.0f;
    if (s > 1.0f) s = 1.0f;
    return kMinDB + (kMaxDB - kMinDB) * s;
}
static float DBToScalar(float db) {
    if (db < kMinDB) db = kMinDB;
    if (db > kMaxDB) db = kMaxDB;
    return (db - kMinDB) / (kMaxDB - kMinDB);
}
static float ScalarToGain(float s) {
    if (s <= 0.0f) return 0.0f;
    if (s >= 1.0f) return 1.0f;
    return powf(10.0f, ScalarToDB(s) / 20.0f);
}
static void SetVolumeScalar(float s) {
    if (!(s >= 0.0f)) s = 0.0f; // also catches NaN
    if (s > 1.0f) s = 1.0f;
    atomic_store_explicit(&gVolumeScalar, s, memory_order_relaxed);
    atomic_store_explicit(&gVolumeGain, ScalarToGain(s), memory_order_relaxed);
}

// ---------------------------------------------------------------------------
// Format helpers

static AudioStreamBasicDescription StreamFormat(void) {
    AudioStreamBasicDescription f;
    memset(&f, 0, sizeof f);
    f.mSampleRate = kSampleRate;
    f.mFormatID = kAudioFormatLinearPCM;
    f.mFormatFlags = kAudioFormatFlagsNativeFloatPacked;
    f.mBytesPerPacket = kBytesPerFrame;
    f.mFramesPerPacket = 1;
    f.mBytesPerFrame = kBytesPerFrame;
    f.mChannelsPerFrame = kChannels;
    f.mBitsPerChannel = 32;
    return f;
}

static Boolean FormatIsSupported(const AudioStreamBasicDescription* f) {
    return f->mSampleRate == kSampleRate && f->mFormatID == kAudioFormatLinearPCM
        && f->mFormatFlags == kAudioFormatFlagsNativeFloatPacked
        && f->mBytesPerPacket == kBytesPerFrame && f->mFramesPerPacket == 1
        && f->mBytesPerFrame == kBytesPerFrame && f->mChannelsPerFrame == kChannels
        && f->mBitsPerChannel == 32;
}

// ---------------------------------------------------------------------------
// Property plumbing. One getter serves HasProperty, GetPropertyDataSize and GetPropertyData.

typedef struct {
    UInt32  bufSize;   // capacity of outData (ignored when sizeOnly)
    UInt32* outSize;
    void*   outData;
    Boolean sizeOnly;
} Out;

static OSStatus RetFixed(const Out* o, const void* src, UInt32 size) {
    *o->outSize = size;
    if (o->sizeOnly) return kAudioHardwareNoError;
    if (o->bufSize < size) return kAudioHardwareBadPropertySizeError;
    memcpy(o->outData, src, size);
    return kAudioHardwareNoError;
}

static OSStatus RetArray(const Out* o, const void* src, UInt32 elemSize, UInt32 count) {
    if (o->sizeOnly) { *o->outSize = elemSize * count; return kAudioHardwareNoError; }
    UInt32 fit = o->bufSize / elemSize;
    if (fit > count) fit = count;
    if (fit) memcpy(o->outData, src, fit * elemSize);
    *o->outSize = fit * elemSize;
    return kAudioHardwareNoError;
}

#define RET_U32(o, v)  do { UInt32  _v = (UInt32)(v); return RetFixed((o), &_v, sizeof _v); } while (0)
#define RET_F32(o, v)  do { Float32 _v = (v);         return RetFixed((o), &_v, sizeof _v); } while (0)
#define RET_STR(o, s)  do { CFStringRef _v = (s);     return RetFixed((o), &_v, sizeof _v); } while (0)

// Class matching for the OwnedObjects qualifier.
static Boolean ObjectMatchesClass(AudioObjectID obj, AudioClassID c) {
    if (c == kAudioObjectClassID) return true;
    switch (obj) {
        case kObj_InputStream:
        case kObj_OutputStream:
            return c == kAudioStreamClassID;
        case kObj_Volume:
            return c == kAudioControlClassID || c == kAudioLevelControlClassID || c == kAudioVolumeControlClassID;
        case kObj_Mute:
            return c == kAudioControlClassID || c == kAudioBooleanControlClassID || c == kAudioMuteControlClassID;
        default:
            return false;
    }
}

static OSStatus RetOwned(const Out* o, const AudioObjectID* candidates, UInt32 n,
                         UInt32 qualSize, const void* qual) {
    AudioObjectID picked[8];
    UInt32 count = 0;
    UInt32 nq = qual ? qualSize / (UInt32)sizeof(AudioClassID) : 0;
    const AudioClassID* qc = (const AudioClassID*)qual;
    for (UInt32 i = 0; i < n && count < 8; i++) {
        Boolean ok = (nq == 0);
        for (UInt32 q = 0; q < nq && !ok; q++) ok = ObjectMatchesClass(candidates[i], qc[q]);
        if (ok) picked[count++] = candidates[i];
    }
    return RetArray(o, picked, sizeof(AudioObjectID), count);
}

static Boolean IsKnownObject(AudioObjectID obj) {
    return obj >= kObj_PlugIn && obj <= kObj_Mute;
}

static OSStatus GetProperty(AudioObjectID obj, const AudioObjectPropertyAddress* a,
                            UInt32 qualSize, const void* qual, const Out* o) {
    if (!IsKnownObject(obj)) return kAudioHardwareBadObjectError;

    // ----- Plug-in -----
    if (obj == kObj_PlugIn) {
        switch (a->mSelector) {
            case kAudioObjectPropertyBaseClass:   RET_U32(o, kAudioObjectClassID);
            case kAudioObjectPropertyClass:       RET_U32(o, kAudioPlugInClassID);
            case kAudioObjectPropertyOwner:       RET_U32(o, kAudioObjectUnknown);
            case kAudioObjectPropertyManufacturer: RET_STR(o, kManufacturerName);
            case kAudioObjectPropertyOwnedObjects:
            case kAudioPlugInPropertyDeviceList: {
                AudioObjectID d = kObj_Device;
                return RetArray(o, &d, sizeof d, 1);
            }
            case kAudioPlugInPropertyBoxList:
                return RetArray(o, NULL, sizeof(AudioObjectID), 0);
            case kAudioPlugInPropertyTranslateUIDToBox:
                RET_U32(o, kAudioObjectUnknown);
            case kAudioPlugInPropertyTranslateUIDToDevice: {
                if (!o->sizeOnly && o->bufSize < sizeof(AudioObjectID)) return kAudioHardwareBadPropertySizeError;
                if (qualSize != sizeof(CFStringRef) || qual == NULL) return kAudioHardwareBadPropertySizeError;
                CFStringRef uid = *(const CFStringRef*)qual;
                AudioObjectID r = (uid && CFStringCompare(uid, kDeviceUID, 0) == kCFCompareEqualTo)
                                      ? (AudioObjectID)kObj_Device : (AudioObjectID)kAudioObjectUnknown;
                return RetFixed(o, &r, sizeof r);
            }
            case kAudioPlugInPropertyResourceBundle:
                RET_STR(o, CFSTR(""));
        }
        return kAudioHardwareUnknownPropertyError;
    }

    // ----- Device -----
    if (obj == kObj_Device) {
        switch (a->mSelector) {
            case kAudioObjectPropertyBaseClass:   RET_U32(o, kAudioObjectClassID);
            case kAudioObjectPropertyClass:       RET_U32(o, kAudioDeviceClassID);
            case kAudioObjectPropertyOwner:       RET_U32(o, kObj_PlugIn);
            case kAudioObjectPropertyName:        RET_STR(o, kDeviceName);
            case kAudioObjectPropertyModelName:   RET_STR(o, kDeviceName);
            case kAudioObjectPropertyManufacturer: RET_STR(o, kManufacturerName);
            case kAudioDevicePropertyDeviceUID:   RET_STR(o, kDeviceUID);
            case kAudioDevicePropertyModelUID:    RET_STR(o, kDeviceModelUID);
            case kAudioDevicePropertyTransportType: RET_U32(o, kAudioDeviceTransportTypeVirtual);
            case kAudioDevicePropertyRelatedDevices: {
                AudioObjectID d = kObj_Device;
                return RetArray(o, &d, sizeof d, 1);
            }
            case kAudioDevicePropertyClockDomain:  RET_U32(o, 0);
            case kAudioDevicePropertyDeviceIsAlive: RET_U32(o, 1);
            case kAudioDevicePropertyDeviceIsRunning: {
                pthread_mutex_lock(&gStateMutex);
                UInt32 running = gIOCount > 0 ? 1 : 0;
                pthread_mutex_unlock(&gStateMutex);
                RET_U32(o, running);
            }
            case kAudioDevicePropertyDeviceCanBeDefaultDevice:
                // The loopback input must never become the default input.
                RET_U32(o, a->mScope == kAudioObjectPropertyScopeInput ? 0 : 1);
            case kAudioDevicePropertyDeviceCanBeDefaultSystemDevice:
                RET_U32(o, 0); // no system alert sounds
            case kAudioDevicePropertyLatency:      RET_U32(o, 0);
            case kAudioDevicePropertySafetyOffset: RET_U32(o, 0);
            case kAudioDevicePropertyZeroTimeStampPeriod: RET_U32(o, kZeroTimeStampPeriod);
            case kAudioDevicePropertyIsHidden:     RET_U32(o, 0);
            case kAudioDevicePropertyNominalSampleRate: {
                Float64 r = kSampleRate;
                return RetFixed(o, &r, sizeof r);
            }
            case kAudioDevicePropertyAvailableNominalSampleRates: {
                AudioValueRange r = { kSampleRate, kSampleRate };
                return RetArray(o, &r, sizeof r, 1);
            }
            case kAudioDevicePropertyPreferredChannelsForStereo: {
                UInt32 ch[2] = { 1, 2 };
                return RetFixed(o, ch, sizeof ch);
            }
            case kAudioDevicePropertyPreferredChannelLayout: {
                UInt32 size = (UInt32)(offsetof(AudioChannelLayout, mChannelDescriptions)
                                       + kChannels * sizeof(AudioChannelDescription));
                if (o->sizeOnly) { *o->outSize = size; return kAudioHardwareNoError; }
                if (o->bufSize < size) return kAudioHardwareBadPropertySizeError;
                AudioChannelLayout* l = (AudioChannelLayout*)o->outData;
                memset(l, 0, size);
                l->mChannelLayoutTag = kAudioChannelLayoutTag_UseChannelDescriptions;
                l->mNumberChannelDescriptions = kChannels;
                l->mChannelDescriptions[0].mChannelLabel = kAudioChannelLabel_Left;
                l->mChannelDescriptions[1].mChannelLabel = kAudioChannelLabel_Right;
                *o->outSize = size;
                return kAudioHardwareNoError;
            }
            case kAudioDevicePropertyStreams: {
                AudioObjectID in = kObj_InputStream, out = kObj_OutputStream;
                if (a->mScope == kAudioObjectPropertyScopeInput)  return RetArray(o, &in, sizeof in, 1);
                if (a->mScope == kAudioObjectPropertyScopeOutput) return RetArray(o, &out, sizeof out, 1);
                AudioObjectID both[2] = { in, out };
                return RetArray(o, both, sizeof(AudioObjectID), 2);
            }
            case kAudioObjectPropertyControlList: {
                AudioObjectID c[2] = { kObj_Volume, kObj_Mute };
                return RetArray(o, c, sizeof(AudioObjectID), 2);
            }
            case kAudioObjectPropertyOwnedObjects: {
                AudioObjectID all[4] = { kObj_InputStream, kObj_OutputStream, kObj_Volume, kObj_Mute };
                return RetOwned(o, all, 4, qualSize, qual);
            }
        }
        return kAudioHardwareUnknownPropertyError;
    }

    // ----- Streams -----
    if (obj == kObj_InputStream || obj == kObj_OutputStream) {
        Boolean isInput = (obj == kObj_InputStream);
        switch (a->mSelector) {
            case kAudioObjectPropertyBaseClass:   RET_U32(o, kAudioObjectClassID);
            case kAudioObjectPropertyClass:       RET_U32(o, kAudioStreamClassID);
            case kAudioObjectPropertyOwner:       RET_U32(o, kObj_Device);
            case kAudioObjectPropertyOwnedObjects:
                return RetArray(o, NULL, sizeof(AudioObjectID), 0);
            case kAudioStreamPropertyIsActive:    RET_U32(o, 1);
            case kAudioStreamPropertyDirection:   RET_U32(o, isInput ? 1 : 0);
            case kAudioStreamPropertyTerminalType:
                RET_U32(o, isInput ? kAudioStreamTerminalTypeLine : kAudioStreamTerminalTypeSpeaker);
            case kAudioStreamPropertyStartingChannel: RET_U32(o, 1);
            case kAudioStreamPropertyLatency:     RET_U32(o, 0);
            case kAudioStreamPropertyVirtualFormat:
            case kAudioStreamPropertyPhysicalFormat: {
                AudioStreamBasicDescription f = StreamFormat();
                return RetFixed(o, &f, sizeof f);
            }
            case kAudioStreamPropertyAvailableVirtualFormats:
            case kAudioStreamPropertyAvailablePhysicalFormats: {
                AudioStreamRangedDescription r;
                r.mFormat = StreamFormat();
                r.mSampleRateRange.mMinimum = kSampleRate;
                r.mSampleRateRange.mMaximum = kSampleRate;
                return RetArray(o, &r, sizeof r, 1);
            }
        }
        return kAudioHardwareUnknownPropertyError;
    }

    // ----- Controls -----
    Boolean isVolume = (obj == kObj_Volume);
    switch (a->mSelector) {
        case kAudioObjectPropertyBaseClass:
            RET_U32(o, isVolume ? kAudioLevelControlClassID : kAudioBooleanControlClassID);
        case kAudioObjectPropertyClass:
            RET_U32(o, isVolume ? kAudioVolumeControlClassID : kAudioMuteControlClassID);
        case kAudioObjectPropertyOwner:       RET_U32(o, kObj_Device);
        case kAudioObjectPropertyOwnedObjects:
            return RetArray(o, NULL, sizeof(AudioObjectID), 0);
        case kAudioControlPropertyScope:      RET_U32(o, kAudioObjectPropertyScopeOutput);
        case kAudioControlPropertyElement:    RET_U32(o, kAudioObjectPropertyElementMain);
    }
    if (isVolume) {
        switch (a->mSelector) {
            case kAudioLevelControlPropertyScalarValue:
                RET_F32(o, atomic_load_explicit(&gVolumeScalar, memory_order_relaxed));
            case kAudioLevelControlPropertyDecibelValue:
                RET_F32(o, ScalarToDB(atomic_load_explicit(&gVolumeScalar, memory_order_relaxed)));
            case kAudioLevelControlPropertyDecibelRange: {
                AudioValueRange r = { kMinDB, kMaxDB };
                return RetFixed(o, &r, sizeof r);
            }
            case kAudioLevelControlPropertyConvertScalarToDecibels:
            case kAudioLevelControlPropertyConvertDecibelsToScalar: {
                if (o->sizeOnly) { *o->outSize = sizeof(Float32); return kAudioHardwareNoError; }
                if (o->bufSize < sizeof(Float32)) return kAudioHardwareBadPropertySizeError;
                Float32 v = *(Float32*)o->outData;
                *(Float32*)o->outData = (a->mSelector == kAudioLevelControlPropertyConvertScalarToDecibels)
                                            ? ScalarToDB(v) : DBToScalar(v);
                *o->outSize = sizeof(Float32);
                return kAudioHardwareNoError;
            }
        }
    } else if (a->mSelector == kAudioBooleanControlPropertyValue) {
        RET_U32(o, atomic_load_explicit(&gMuted, memory_order_relaxed) ? 1 : 0);
    }
    return kAudioHardwareUnknownPropertyError;
}

static Boolean PropertyIsSettable(AudioObjectID obj, const AudioObjectPropertyAddress* a) {
    switch (obj) {
        case kObj_Device:
            return a->mSelector == kAudioDevicePropertyNominalSampleRate;
        case kObj_InputStream:
        case kObj_OutputStream:
            return a->mSelector == kAudioStreamPropertyVirtualFormat
                || a->mSelector == kAudioStreamPropertyPhysicalFormat;
        case kObj_Volume:
            return a->mSelector == kAudioLevelControlPropertyScalarValue
                || a->mSelector == kAudioLevelControlPropertyDecibelValue;
        case kObj_Mute:
            return a->mSelector == kAudioBooleanControlPropertyValue;
        default:
            return false;
    }
}

// ---------------------------------------------------------------------------
// IUnknown + lifecycle

static HRESULT STDMETHODCALLTYPE OD_QueryInterface(void* inDriver, REFIID inUUID, LPVOID* outInterface) {
    if (inDriver != gDriverRef || outInterface == NULL) return kAudioHardwareBadObjectError;
    CFUUIDRef requested = CFUUIDCreateFromUUIDBytes(NULL, inUUID);
    if (requested == NULL) return kAudioHardwareIllegalOperationError;
    HRESULT result = E_NOINTERFACE;
    if (CFEqual(requested, IUnknownUUID) || CFEqual(requested, kAudioServerPlugInDriverInterfaceUUID)) {
        atomic_fetch_add(&gRefCount, 1);
        *outInterface = gDriverRef;
        result = S_OK;
    } else {
        *outInterface = NULL;
    }
    CFRelease(requested);
    return result;
}

static ULONG STDMETHODCALLTYPE OD_AddRef(void* inDriver) {
    if (inDriver != gDriverRef) return 0;
    return atomic_fetch_add(&gRefCount, 1) + 1;
}

static ULONG STDMETHODCALLTYPE OD_Release(void* inDriver) {
    if (inDriver != gDriverRef) return 0;
    uint32_t cur = atomic_load(&gRefCount);
    while (cur > 0 && !atomic_compare_exchange_weak(&gRefCount, &cur, cur - 1)) { }
    return cur > 0 ? cur - 1 : 0; // storage is static; nothing to free
}

static OSStatus OD_Initialize(AudioServerPlugInDriverRef inDriver, AudioServerPlugInHostRef inHost) {
    if (inDriver != gDriverRef) return kAudioHardwareBadObjectError;
    gHost = inHost;
    mach_timebase_info_data_t tb;
    mach_timebase_info(&tb);
    double ticksPerSecond = 1.0e9 * (double)tb.denom / (double)tb.numer;
    gHostTicksPerFrame = ticksPerSecond / kSampleRate;
    return kAudioHardwareNoError;
}

static OSStatus OD_CreateDevice(AudioServerPlugInDriverRef d, CFDictionaryRef desc,
                                const AudioServerPlugInClientInfo* c, AudioObjectID* out) {
    (void)d; (void)desc; (void)c; (void)out;
    return kAudioHardwareUnsupportedOperationError;
}
static OSStatus OD_DestroyDevice(AudioServerPlugInDriverRef d, AudioObjectID dev) {
    (void)d; (void)dev;
    return kAudioHardwareUnsupportedOperationError;
}
static OSStatus OD_AddDeviceClient(AudioServerPlugInDriverRef d, AudioObjectID dev,
                                   const AudioServerPlugInClientInfo* c) {
    (void)d; (void)dev; (void)c;
    return kAudioHardwareNoError;
}
static OSStatus OD_RemoveDeviceClient(AudioServerPlugInDriverRef d, AudioObjectID dev,
                                      const AudioServerPlugInClientInfo* c) {
    (void)d; (void)dev; (void)c;
    return kAudioHardwareNoError;
}
static OSStatus OD_PerformConfigChange(AudioServerPlugInDriverRef d, AudioObjectID dev,
                                       UInt64 action, void* info) {
    (void)d; (void)dev; (void)action; (void)info;
    return kAudioHardwareNoError;
}
static OSStatus OD_AbortConfigChange(AudioServerPlugInDriverRef d, AudioObjectID dev,
                                     UInt64 action, void* info) {
    (void)d; (void)dev; (void)action; (void)info;
    return kAudioHardwareNoError;
}

// ---------------------------------------------------------------------------
// Property entry points

static Boolean OD_HasProperty(AudioServerPlugInDriverRef d, AudioObjectID obj, pid_t pid,
                              const AudioObjectPropertyAddress* a) {
    (void)pid;
    if (d != gDriverRef || a == NULL) return false;
    UInt32 size = 0;
    Out o = { 0, &size, NULL, true };
    return GetProperty(obj, a, 0, NULL, &o) == kAudioHardwareNoError;
}

static OSStatus OD_IsPropertySettable(AudioServerPlugInDriverRef d, AudioObjectID obj, pid_t pid,
                                      const AudioObjectPropertyAddress* a, Boolean* outSettable) {
    (void)pid;
    if (d != gDriverRef) return kAudioHardwareBadObjectError;
    if (a == NULL || outSettable == NULL) return kAudioHardwareIllegalOperationError;
    UInt32 size = 0;
    Out o = { 0, &size, NULL, true };
    OSStatus s = GetProperty(obj, a, 0, NULL, &o);
    if (s != kAudioHardwareNoError) return s;
    *outSettable = PropertyIsSettable(obj, a);
    return kAudioHardwareNoError;
}

static OSStatus OD_GetPropertyDataSize(AudioServerPlugInDriverRef d, AudioObjectID obj, pid_t pid,
                                       const AudioObjectPropertyAddress* a, UInt32 qualSize,
                                       const void* qual, UInt32* outSize) {
    (void)pid;
    if (d != gDriverRef) return kAudioHardwareBadObjectError;
    if (a == NULL || outSize == NULL) return kAudioHardwareIllegalOperationError;
    Out o = { 0, outSize, NULL, true };
    return GetProperty(obj, a, qualSize, qual, &o);
}

static OSStatus OD_GetPropertyData(AudioServerPlugInDriverRef d, AudioObjectID obj, pid_t pid,
                                   const AudioObjectPropertyAddress* a, UInt32 qualSize,
                                   const void* qual, UInt32 inDataSize, UInt32* outSize, void* outData) {
    (void)pid;
    if (d != gDriverRef) return kAudioHardwareBadObjectError;
    if (a == NULL || outSize == NULL || outData == NULL) return kAudioHardwareIllegalOperationError;
    Out o = { inDataSize, outSize, outData, false };
    return GetProperty(obj, a, qualSize, qual, &o);
}

static void NotifyChanged(AudioObjectID obj, const AudioObjectPropertyAddress* addrs, UInt32 n) {
    if (gHost && gHost->PropertiesChanged) gHost->PropertiesChanged(gHost, obj, n, addrs);
}

static OSStatus OD_SetPropertyData(AudioServerPlugInDriverRef d, AudioObjectID obj, pid_t pid,
                                   const AudioObjectPropertyAddress* a, UInt32 qualSize,
                                   const void* qual, UInt32 inDataSize, const void* inData) {
    (void)pid; (void)qualSize; (void)qual;
    if (d != gDriverRef) return kAudioHardwareBadObjectError;
    if (a == NULL || inData == NULL) return kAudioHardwareIllegalOperationError;
    if (!IsKnownObject(obj)) return kAudioHardwareBadObjectError;

    if (obj == kObj_Volume &&
        (a->mSelector == kAudioLevelControlPropertyScalarValue ||
         a->mSelector == kAudioLevelControlPropertyDecibelValue)) {
        if (inDataSize != sizeof(Float32)) return kAudioHardwareBadPropertySizeError;
        Float32 v = *(const Float32*)inData;
        if (v != v) return kAudioHardwareIllegalOperationError; // NaN
        SetVolumeScalar(a->mSelector == kAudioLevelControlPropertyScalarValue ? v : DBToScalar(v));
        AudioObjectPropertyAddress changed[2] = {
            { kAudioLevelControlPropertyScalarValue,  kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain },
            { kAudioLevelControlPropertyDecibelValue, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain },
        };
        NotifyChanged(kObj_Volume, changed, 2);
        return kAudioHardwareNoError;
    }
    if (obj == kObj_Mute && a->mSelector == kAudioBooleanControlPropertyValue) {
        if (inDataSize != sizeof(UInt32)) return kAudioHardwareBadPropertySizeError;
        atomic_store_explicit(&gMuted, *(const UInt32*)inData ? 1 : 0, memory_order_relaxed);
        AudioObjectPropertyAddress changed = { kAudioBooleanControlPropertyValue,
            kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
        NotifyChanged(kObj_Mute, &changed, 1);
        return kAudioHardwareNoError;
    }
    if (obj == kObj_Device && a->mSelector == kAudioDevicePropertyNominalSampleRate) {
        if (inDataSize != sizeof(Float64)) return kAudioHardwareBadPropertySizeError;
        return *(const Float64*)inData == kSampleRate ? kAudioHardwareNoError : kAudioHardwareIllegalOperationError;
    }
    if ((obj == kObj_InputStream || obj == kObj_OutputStream) &&
        (a->mSelector == kAudioStreamPropertyVirtualFormat || a->mSelector == kAudioStreamPropertyPhysicalFormat)) {
        if (inDataSize != sizeof(AudioStreamBasicDescription)) return kAudioHardwareBadPropertySizeError;
        return FormatIsSupported((const AudioStreamBasicDescription*)inData)
                   ? kAudioHardwareNoError : kAudioDeviceUnsupportedFormatError;
    }

    // Distinguish "exists but read-only" from "unknown".
    UInt32 size = 0;
    Out o = { 0, &size, NULL, true };
    OSStatus s = GetProperty(obj, a, 0, NULL, &o);
    return s == kAudioHardwareNoError ? kAudioHardwareIllegalOperationError : s;
}

// ---------------------------------------------------------------------------
// IO

static OSStatus OD_StartIO(AudioServerPlugInDriverRef d, AudioObjectID dev, UInt32 client) {
    (void)client;
    if (d != gDriverRef) return kAudioHardwareBadObjectError;
    if (dev != kObj_Device) return kAudioHardwareBadObjectError;
    pthread_mutex_lock(&gStateMutex);
    OSStatus s = kAudioHardwareNoError;
    if (gIOCount == UINT32_MAX) {
        s = kAudioHardwareIllegalOperationError;
    } else {
        if (gIOCount == 0) {
            // New timeline: clear any audio left over from a previous run.
            memset(gRing, 0, sizeof gRing);
            atomic_store(&gValidEnd, 0);
            atomic_store(&gAnchorHostTime, mach_absolute_time());
        }
        gIOCount++;
    }
    pthread_mutex_unlock(&gStateMutex);
    return s;
}

static OSStatus OD_StopIO(AudioServerPlugInDriverRef d, AudioObjectID dev, UInt32 client) {
    (void)client;
    if (d != gDriverRef) return kAudioHardwareBadObjectError;
    if (dev != kObj_Device) return kAudioHardwareBadObjectError;
    pthread_mutex_lock(&gStateMutex);
    OSStatus s = kAudioHardwareNoError;
    if (gIOCount == 0) s = kAudioHardwareIllegalOperationError; else gIOCount--;
    pthread_mutex_unlock(&gStateMutex);
    return s;
}

// Stateless clock: the zero timestamp is the most recent multiple of the period since the anchor.
static OSStatus OD_GetZeroTimeStamp(AudioServerPlugInDriverRef d, AudioObjectID dev, UInt32 client,
                                    Float64* outSampleTime, UInt64* outHostTime, UInt64* outSeed) {
    (void)client;
    if (d != gDriverRef || dev != kObj_Device) return kAudioHardwareBadObjectError;
    uint64_t anchor = atomic_load_explicit(&gAnchorHostTime, memory_order_relaxed);
    uint64_t now = mach_absolute_time();
    double ticksPerPeriod = gHostTicksPerFrame * (double)kZeroTimeStampPeriod;
    uint64_t periods = 0;
    if (now > anchor && ticksPerPeriod > 0.0) periods = (uint64_t)((double)(now - anchor) / ticksPerPeriod);
    *outSampleTime = (Float64)(periods * (uint64_t)kZeroTimeStampPeriod);
    *outHostTime = anchor + (uint64_t)((double)periods * ticksPerPeriod);
    *outSeed = 1;
    return kAudioHardwareNoError;
}

static OSStatus OD_WillDoIOOperation(AudioServerPlugInDriverRef d, AudioObjectID dev, UInt32 client,
                                     UInt32 op, Boolean* outWillDo, Boolean* outInPlace) {
    (void)client;
    if (d != gDriverRef || dev != kObj_Device) return kAudioHardwareBadObjectError;
    *outWillDo = (op == kAudioServerPlugInIOOperationReadInput || op == kAudioServerPlugInIOOperationWriteMix);
    *outInPlace = true;
    return kAudioHardwareNoError;
}

static OSStatus OD_BeginIOOperation(AudioServerPlugInDriverRef d, AudioObjectID dev, UInt32 client,
                                    UInt32 op, UInt32 frames, const AudioServerPlugInIOCycleInfo* info) {
    (void)d; (void)dev; (void)client; (void)op; (void)frames; (void)info;
    return kAudioHardwareNoError;
}
static OSStatus OD_EndIOOperation(AudioServerPlugInDriverRef d, AudioObjectID dev, UInt32 client,
                                  UInt32 op, UInt32 frames, const AudioServerPlugInIOCycleInfo* info) {
    (void)d; (void)dev; (void)client; (void)op; (void)frames; (void)info;
    return kAudioHardwareNoError;
}

// Copy `frames` frames from the ring starting at sample time `start` into dst (no validity check).
static void RingRead(float* dst, int64_t start, UInt32 frames) {
    UInt32 idx = (UInt32)((uint64_t)start & kRingMask);
    UInt32 first = kRingFrames - idx;
    if (first > frames) first = frames;
    memcpy(dst, &gRing[idx * kChannels], (size_t)first * kBytesPerFrame);
    if (first < frames) memcpy(dst + first * kChannels, &gRing[0], (size_t)(frames - first) * kBytesPerFrame);
}

static void RingZero(int64_t start, UInt32 frames) {
    UInt32 idx = (UInt32)((uint64_t)start & kRingMask);
    UInt32 first = kRingFrames - idx;
    if (first > frames) first = frames;
    memset(&gRing[idx * kChannels], 0, (size_t)first * kBytesPerFrame);
    if (first < frames) memset(&gRing[0], 0, (size_t)(frames - first) * kBytesPerFrame);
}

static void RingWrite(const float* src, int64_t start, UInt32 frames, float gain) {
    UInt32 idx = (UInt32)((uint64_t)start & kRingMask);
    UInt32 first = kRingFrames - idx;
    if (first > frames) first = frames;
    UInt32 second = frames - first;
    float* d0 = &gRing[idx * kChannels];
    if (gain == 1.0f) {
        memcpy(d0, src, (size_t)first * kBytesPerFrame);
        if (second) memcpy(&gRing[0], src + first * kChannels, (size_t)second * kBytesPerFrame);
    } else {
        for (UInt32 i = 0; i < first * kChannels; i++) d0[i] = src[i] * gain;
        const float* s1 = src + first * kChannels;
        for (UInt32 i = 0; i < second * kChannels; i++) gRing[i] = s1[i] * gain;
    }
}

static OSStatus OD_DoIOOperation(AudioServerPlugInDriverRef d, AudioObjectID dev, AudioObjectID stream,
                                 UInt32 client, UInt32 op, UInt32 frames,
                                 const AudioServerPlugInIOCycleInfo* info,
                                 void* mainBuffer, void* secondaryBuffer) {
    (void)client; (void)secondaryBuffer;
    if (d != gDriverRef || dev != kObj_Device) return kAudioHardwareBadObjectError;
    if (mainBuffer == NULL || info == NULL || frames == 0) return kAudioHardwareNoError;
    if (frames > kRingFrames) return kAudioHardwareIllegalOperationError;

    if (op == kAudioServerPlugInIOOperationWriteMix && stream == kObj_OutputStream) {
        int64_t t = (int64_t)info->mOutputTime.mSampleTime;
        if (t < 0) return kAudioHardwareNoError;
        int64_t validEnd = atomic_load_explicit(&gValidEnd, memory_order_relaxed);
        if (t > validEnd) {
            // Skipped ahead (output idle for a while): blank the gap so stale audio can't replay.
            int64_t gapStart = validEnd;
            if (t - gapStart > (int64_t)kRingFrames) gapStart = t - (int64_t)kRingFrames;
            RingZero(gapStart, (UInt32)(t - gapStart));
        }
        float gain = atomic_load_explicit(&gMuted, memory_order_relaxed)
                         ? 0.0f : atomic_load_explicit(&gVolumeGain, memory_order_relaxed);
        RingWrite((const float*)mainBuffer, t, frames, gain);
        int64_t end = t + (int64_t)frames;
        if (end > validEnd) atomic_store_explicit(&gValidEnd, end, memory_order_release);
        return kAudioHardwareNoError;
    }

    if (op == kAudioServerPlugInIOOperationReadInput && stream == kObj_InputStream) {
        float* dst = (float*)mainBuffer;
        int64_t t = (int64_t)info->mInputTime.mSampleTime;
        int64_t validEnd = atomic_load_explicit(&gValidEnd, memory_order_acquire);
        int64_t lo = validEnd - (int64_t)kRingFrames;   // older frames have been overwritten
        if (lo < 0) lo = 0;
        int64_t end = t + (int64_t)frames;
        int64_t vs = t > lo ? t : lo;                    // valid range [vs, ve)
        int64_t ve = end < validEnd ? end : validEnd;
        if (t < 0 || vs >= ve) {
            memset(dst, 0, (size_t)frames * kBytesPerFrame);
            return kAudioHardwareNoError;
        }
        if (vs > t) memset(dst, 0, (size_t)(vs - t) * kBytesPerFrame);
        RingRead(dst + (vs - t) * kChannels, vs, (UInt32)(ve - vs));
        if (ve < end) memset(dst + (ve - t) * kChannels, 0, (size_t)(end - ve) * kBytesPerFrame);
        return kAudioHardwareNoError;
    }
    return kAudioHardwareNoError;
}

// ---------------------------------------------------------------------------
// Factory

static AudioServerPlugInDriverInterface gDriverInterface = {
    NULL,
    OD_QueryInterface,
    OD_AddRef,
    OD_Release,
    OD_Initialize,
    OD_CreateDevice,
    OD_DestroyDevice,
    OD_AddDeviceClient,
    OD_RemoveDeviceClient,
    OD_PerformConfigChange,
    OD_AbortConfigChange,
    OD_HasProperty,
    OD_IsPropertySettable,
    OD_GetPropertyDataSize,
    OD_GetPropertyData,
    OD_SetPropertyData,
    OD_StartIO,
    OD_StopIO,
    OD_GetZeroTimeStamp,
    OD_WillDoIOOperation,
    OD_BeginIOOperation,
    OD_DoIOOperation,
    OD_EndIOOperation,
};

__attribute__((visibility("default")))
void* OpenDisplayAudio_Create(CFAllocatorRef allocator, CFUUIDRef requestedTypeUUID) {
    (void)allocator;
    if (requestedTypeUUID == NULL || !CFEqual(requestedTypeUUID, kAudioServerPlugInTypeUUID)) return NULL;
    atomic_fetch_add(&gRefCount, 1);
    return gDriverRef;
}
