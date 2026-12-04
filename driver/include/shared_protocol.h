#pragma once
/*
 * shared_protocol.h — User-Mode (noise-ditch.exe) <-> Kernel-Mode (NoiseDitchVAD.sys) ABI
 *
 * Allows noise-ditch.exe to push denoised 48 kHz mono 10 ms PCM frames directly into the
 * virtual microphone capture pin without exposing a separate virtual speaker output device.
 */

#ifdef _KERNEL_MODE
#include <ntddk.h>
#else
#include <stdint.h>
#include <winioctl.h>
#endif

#define NOISEDITCH_DEVICE_PATH_W    L"\\\\.\\NoiseDitchVAD"
#define NOISEDITCH_SAMPLE_RATE      48000u
#define NOISEDITCH_CHANNELS         1u
#define NOISEDITCH_FRAME_SAMPLES    480u   /* 10 ms @ 48 kHz */
#define NOISEDITCH_PROTOCOL_VERSION 1u

/* Custom device type (0x8000..0xFFFF reserved for vendors) */
#define FILE_DEVICE_NOISEDITCH      0x8420u

/*
 * Push one or more mono 16-bit PCM frames (48 kHz) into the kernel capture ring buffer.
 * InputBuffer:  NoiseDitchPcmPacket
 * OutputBuffer: NULL
 */
#define IOCTL_NOISEDITCH_WRITE_PCM \
    CTL_CODE(FILE_DEVICE_NOISEDITCH, 0x801, METHOD_NEITHER, FILE_WRITE_ACCESS)

/*
 * Query current driver health, active capture state, and underrun/overrun counters.
 * InputBuffer:  NULL
 * OutputBuffer: NoiseDitchDriverStatus
 */
#define IOCTL_NOISEDITCH_GET_STATUS \
    CTL_CODE(FILE_DEVICE_NOISEDITCH, 0x802, METHOD_BUFFERED, FILE_READ_ACCESS)

#pragma pack(push, 1)
typedef struct _NoiseDitchPcmPacket {
    uint32_t version;                         /* NOISEDITCH_PROTOCOL_VERSION */
    uint32_t sample_count;                    /* <= NOISEDITCH_FRAME_SAMPLES (480) */
    int16_t  samples[NOISEDITCH_FRAME_SAMPLES];
} NoiseDitchPcmPacket;

typedef struct _NoiseDitchDriverStatus {
    uint32_t version;
    uint32_t sample_rate;
    uint32_t capture_active;                  /* 1 when a softphone is recording from Noise Ditch Mic */
    uint32_t buffered_samples;                /* current ring buffer fill */
    uint32_t underruns;
    uint32_t overruns;
} NoiseDitchDriverStatus;
#pragma pack(pop)
