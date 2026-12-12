# Audio: Wave resources, EA stream framing, EA-XAS

Sounds are `Wave` resources (the largest resource type by count: 216,393 entries in the game copy). A Wave holds a
small header and up to three segments (intro, loop, outro); each segment is either audio in memory, framed as an EA
audio core stream, or a stub whose audio is a separate streamed entry. The PC's in-memory audio is EA-XAS v1 (4-bit
ADPCM), its streamed audio EALayer3; the Xbox 360's audio is EA-XMA (XMA2 packets).

The suite reads Waves from BFBC2 (PC and Xbox 360) and Battlefield 1943, and writes BFBC2 PC Waves with EA-XAS audio
(the Xbox 360 -> PC and BF1943 -> BFBC2 conversions): `bfbc2-console-convert/audio.py`, `bc2_formats::wave` (the
resource and stream framing), `bc2_formats::audioframe` (XMA parts, the RIFF wrapper, DICE's XAS blocks) and
`bc2_convert::audio` (the EA-XAS codec). The Wave layout was decoded by the suite from the twins the two platforms
share.

## The Wave resource

### WAVE-HDR-1: BFBC2 Wave header

Status: **verified** · Variants: PC, Xbox 360

Six 32-bit words (PC little-endian, Xbox 360 big-endian), then the segments (WAVE-SEG-1) from byte 24:

| Offset | Field | Values |
|---|---|---|
| 0x00 | flags << 16 \| id | flags 1 - 4, 0x13, 0x14, 0x23, 0x24, 0x31; id 0 or a 16-bit value (not identified) |
| 0x04 | total samples | intro + loop + outro |
| 0x08 | intro samples | 0: no intro segment |
| 0x0C | channels | 1, 2, 6 |
| 0x10 | outro samples | 0: no outro segment |
| 0x14 | unknown | 0 in most files, 1 - 7 elsewhere |

The words are equal on both platforms for the same sound; only the audio and its sizes differ (the codec).

[data: 35,811 Xbox 360 / PC twins: every word equal (one file's total differs by an edit of DICE's); word 0x14 is 0 in 33,869 files (audio.py's survey)]
[test: xenolith:engines/frostbite/src/wave.rs::wave_round_trip] [test: retired: bfbc2-console-convert/tests/test_wave_native.py::main] [code: xenolith:engines/frostbite/src/wave.rs:97-105] [code: xenolith:engines/frostbite/src/wave.rs:153-164]
[doc: retired: bfbc2-console-convert/audio.py:30-39]

### WAVE-HDR-2: Battlefield 1943 Wave header

Status: **verified** · Variants: BF1943

Big-endian, seven words, then the segments from byte 28:

| Offset | Field | Values |
|---|---|---|
| 0x00 | f32 sample rate | 48000, 44100, 32000, 24000, 11025 |
| 0x04 | 2 | |
| 0x08 | channels | 1, 2 |
| 0x0C | total samples | |
| 0x10 | loop start | = intro samples |
| 0x14 | loop end | intro + loop when there is an outro; total on 6 looping idles; else 0 |
| 0x18 | flags << 16 \| id | as BFBC2's word 0x00 (flags 1 - 4, 0x12, 0x22, 0x32) |

Mapped to BFBC2's words: intro = loop start, outro = total - loop end (when an outro segment exists), word 0x14 = 0.
A NaN rate is refused.

[data: 2,750 BF1943 Wave files read to their exact end]
[test: xenolith:engines/frostbite/src/wave.rs::wave_round_trip] [test: retired: bfbc2-console-convert/tests/test_wave_native.py::main] [code: xenolith:engines/frostbite/src/wave.rs:85-96] [code: xenolith:engines/frostbite/src/wave.rs:134-151]
[doc: retired: bfbc2-console-convert/audio.py:56-66]

### WAVE-SEG-1: Three segments, each a data blob and a stream-information blob

Status: **verified** · Variants: PC, Xbox 360, BF1943

After the header come three segments, intro, loop, outro, each:

| Field | Meaning |
|---|---|
| u32 size | 0: the segment is absent (nothing else follows for it) |
| size bytes | the audio data (WAVE-SEG-2) |
| padding | to a multiple of 4, with the bytes `AD DE AD` (as many as needed) |
| u32 m | the stream information's size (0 for plain in-memory audio) |
| m bytes | stream information (WAVE-SEG-3) |
| padding | to a multiple of 4, `AD DE AD` |

The loop segment is always present. The file ends exactly after the outro segment (or the slot where it would be).
The Xbox 360 leaves the last blob unpadded in a few files.

[data: every Wave of BFBC2's Xbox 360 copy, the PC game copy's twins and BF1943's 2,750 parse to their exact end; 9 Xbox 360 files without the last blob's padding]
[test: xenolith:engines/frostbite/src/wave.rs::wave_round_trip] [code: xenolith:engines/frostbite/src/wave.rs:107-132] [code: xenolith:engines/frostbite/src/wave.rs:12]
[doc: retired: bfbc2-console-convert/audio.py:40-49]

### WAVE-SEG-2: In-memory audio or a streamed stub

Status: **observed** · Variants: PC, Xbox 360, BF1943

A segment's data is either an EA audio core stream (WAVE-STR-1) holding the audio, or, for a streamed segment, a stub:
BFBC2 stores the u32 sample count only, BF1943 the 8-byte SNR header only. The streamed audio is a separate
non-resource entry `<name>_waveDataSns_<n>.res` (n: 0 intro, 1 loop, 2 outro) in `streaming_sounds` or
`streaming_vo_<lang>`.

On the PC: 34,038 loop segments are streamed stubs (most of them 44-byte files: all voice-over and long sounds), 94
streamed with stream information (the 47 six-channel ambiences among them), 1,618 in memory, 61 in memory with stream
information (the head of a streamed sound). Which segments are streamed differs between platforms in a few looping
vehicle sounds.

[data: PC loop segments 34,038 streamed / 94 streamed with information / 1,618 in memory / 61 in memory with information; BF1943 streamed: 1,536 voice-over and 27 other files (audio.py's surveys)]
[doc: retired: bfbc2-console-convert/audio.py:41-55]

### WAVE-SEG-3: Stream information is not decoded

Status: **observed** · Variants: PC, Xbox 360

A streamed segment's (or a preloaded head's) stream information holds EA's stream header and a seek table. Its layout
differs per platform (the Xbox 360's starts `01 10 01 80`, the PC's `C0 06 10 01`) and is not decoded; the suite
copies it as it is and writes 0 for the audio it converts to in-memory audio.

[data: the observed first bytes on both platforms (audio.py)]
[doc: retired: bfbc2-console-convert/audio.py:45-46]

### WAVE-WR-1: Writing a PC Wave

Status: **verified** · Variants: PC

The suite writes the six BFBC2 words little-endian, then each present segment as WAVE-SEG-1 with `AD DE AD` padding
after every blob; a resource without a loop segment is refused. A converted Wave keeps its source's words (BF1943's
mapped as WAVE-HDR-2) and holds all its audio in memory as EA-XAS framed as SPS (a streamed source needs its
`waveDataSns` entry).

[test: xenolith:engines/frostbite/src/wave.rs::wave_round_trip] [test: retired: bfbc2-console-convert/tests/test_audio_native.py::quick] [code: xenolith:engines/frostbite/src/wave.rs:168-205]
[doc: retired: bfbc2-console-convert/audio.py:101-102]

## The EA audio core stream

### WAVE-STR-1: The two header words

Status: **verified** · Variants: PC, Xbox 360, BF1943

Always big-endian, whatever the platform:

| Word | Bits | Field |
|---|---|---|
| header | 31 - 28 | version: 0 (BF1943), 1 (BFBC2) |
| | 27 - 24 | codec: 2 PCM16BE, 3 EA-XMA, 4 EA-XAS, 5 EALayer3 v1, 6 EALayer3 v2 PCM, 7 EALayer3 v2 Spike |
| | 23 - 18 | channels - 1 |
| | 17 - 0 | sample rate (Hz) |
| samples | 31 - 30 | type: 0 in memory (BF1943), 1 stream / SPS (all of BFBC2) |
| | 29 | loop flag: when 1 a u32 loop start follows (no Wave of BFBC2 or BF1943 sets it; the suite refuses it) |
| | 28 - 0 | sample count |

The PC's in-memory streams are EA-XAS (codec 4, all 1,846 of them), its streamed audio EALayer3 v2 (codec 6); the
Xbox 360's audio is EA-XMA (codec 3).

[test: xenolith:engines/frostbite/src/wave.rs::sps_round_trip] [test: xenolith:engines/frostbite/src/wave.rs::snr] [code: xenolith:engines/frostbite/src/wave.rs:210-223]
[doc: retired: bfbc2-console-convert/audio.py:68-79]

### WAVE-STR-2: SPS framing (version 1, BFBC2)

Status: **verified** · Variants: PC, Xbox 360

A version-1 stream is a sequence of blocks, each `u8 kind, u24 size` (big-endian; the size includes these 4 bytes,
at least 4):

| Kind | Block |
|---|---|
| 0x48 | the header: the two words of WAVE-STR-1 (size 12) |
| 0x44 | audio: u32 sample count, then the codec's data (WAVE-STR-4) |
| 0x45 | the end (size 4) |

The header block comes first; the stream ends exactly after the end block. Any other kind is refused. The suite
writes `48 00 00 0C`, the two words, one `0x44` block per audio block, then `45 00 00 04`.

[test: xenolith:engines/frostbite/src/wave.rs::sps_round_trip] [code: xenolith:engines/frostbite/src/wave.rs:239-271] [code: xenolith:engines/frostbite/src/wave.rs:323-337]
[doc: retired: bfbc2-console-convert/audio.py:73-74]

### WAVE-STR-3: SNR / SNS framing (version 0, BF1943)

Status: **verified** · Variants: BF1943

A version-0 stream is the two header words (the SNR header), then blocks of `u32 flags << 24 | size` (big-endian;
size includes the word, at least 8), each an audio block (u32 sample count, then data). In memory: one block,
flags 0. Streamed: the Wave holds the 8-byte SNR header only and the blocks are the SNS entry, the last block's flags
0x80.

[test: xenolith:engines/frostbite/src/wave.rs::snr] [code: xenolith:engines/frostbite/src/wave.rs:276-321]
[doc: retired: bfbc2-console-convert/audio.py:75-77]

### WAVE-STR-4: EA-XMA block data

Status: **verified** · Variants: Xbox 360, BF1943

An EA-XMA audio block holds one part per XMA stream (two channels a stream, the last stream one channel for an odd
count): `u32 n << 2 | 0-3` (big-endian; n the part's bytes including the word), then n - 4 bytes of XMA2 packets
(2,048 bytes a packet, the last one cut short). BFBC2's blocks hold one packet per stream (about 4,096 - 13,000
samples); BF1943's in-memory sounds one block of all packets; BF1943's streams end their last block with zero bytes
after the parts (1,539 of 1,563). Any non-zero byte after the parts is refused. To decode, each stream's parts are
padded to whole packets and wrapped as a RIFF WAVE with an `XMA2WAVEFORMATEX` (format tag 0x166, 2,048-byte packets)
for the xma2 decoder (XMA-DEC-1).

[data: BF1943 streams: 1,539 of 1,563 end their last block with zero bytes]
[test: xenolith:engines/frostbite/src/audioframe.rs::parts_padded_per_stream] [test: xenolith:engines/frostbite/src/audioframe.rs::riff_layout] [code: xenolith:engines/frostbite/src/audioframe.rs:70-101] [code: xenolith:engines/frostbite/src/audioframe.rs:109-143]
[doc: retired: bfbc2-console-convert/audio.py:80-86]

### XMA-DEC-1: Decoding EA-XMA: FFmpeg's xma2 decoder, its C path the reference

Status: **verified** · Variants: Xbox 360, BF1943

Each XMA stream's packets are decoded as `ffmpeg -cpuflags 0 -f wav` decodes the RIFF of WAVE-STR-4, to 16-bit
samples: the WAV demuxer's packets (2,048-byte XMA packets grouped by the PCM packet-size rule), the XMA wrapper
(the first 64 samples dropped, the last frame's trims at the end), WMA Pro frames of 512 samples (FFmpeg's
`wmaprodec.c`, decode flags 0x10d6), its C inverse MDCT, and libswresample's float-to-16-bit rounding. The suite's
decoder (round PR1b-1c; xenolith's `x360-xma` since XM4) is that code ported and gives its samples to the bit. FFmpeg's default run
replaces the C transforms with SIMD ones chosen by the CPU, which add in another order: its samples differ from the
C path's in the last bit, by PC, so the C path is the reference. The game itself decodes in the Xbox 360's XMA
hardware, which no tool reproduces; a difference of one in the last bit is far below EA-XAS's own error (XAS-ENC-1)
when the samples are re-encoded for the PC.

[data: 4,657 XMA streams (BFBC2 Xbox 1,847, BF1943 2,810), 1,039,009,766 samples: identical to ffmpeg 9.0.2 -cpuflags 0 on every stream; against its default (SIMD) run 364 streams identical, 169,447 samples (0.016 %) differ, each by 1]
[test: xenolith:platform/x360-xma/src/mdct.rs::imdct_matches_the_definition] [test: xenolith:platform/x360-xma/src/lib.rs::random_packets_do_not_panic] [test: xenolith:platform/x360-xma/src/lib.rs::s16_rounds_half_to_even_and_saturates] [test: xenolith:platform/x360-xma/src/lib.rs::packet_size_follows_the_pcm_rule] [code: retired: rust/bc2-xma/src/wmapro.rs:1-40] [code: retired: rust/bc2-xma/src/lib.rs:180-240]

## EA-XAS v1

### XAS-FRM-1: Frames: 128 samples of one channel in 76 bytes, frame-major

Status: **verified** · Variants: PC

EA-XAS audio data is a sequence of 76-byte frames, each 128 samples of one channel. Frames are interleaved by
channel: frame 0 of every channel, then frame 1 of every channel, and so on. A frame's 128 samples are four groups of
32 (group g: samples 32g .. 32g + 31).

[test: xenolith:engines/frostbite/src/audio_tests.rs::layout_of_frames] [code: xenolith:engines/frostbite/src/audio.rs:51-53] [code: xenolith:engines/frostbite/src/audio.rs:124-128]
[doc: retired: bfbc2-console-convert/audio.py:87-88]

### XAS-FRM-2: Frame layout

Status: **verified** · Variants: PC

| Bytes | Content |
|---|---|
| 0 - 15 | 4 u32 little-endian, one per group g: bits 0 - 3 the coefficient set (0 - 3), bits 4 - 15 the group's first sample (the top 12 bits of a 16-bit sample), bits 16 - 19 the shift k, bits 20 - 31 the second sample (top 12 bits) |
| 16 - 75 | 15 rows of 4 bytes: row r, byte g holds group g's samples 2 + 2r (high nibble) and 3 + 2r (low nibble) |

[test: xenolith:engines/frostbite/src/audio_tests.rs::layout_of_frames] [test: xenolith:engines/frostbite/src/audio_tests.rs::frames_decode_as_the_reference] [code: xenolith:engines/frostbite/src/audio.rs:276-303]
[doc: retired: bfbc2-console-convert/audio.py:89-91]

### XAS-DEC-1: Decoding a group

Status: **verified** · Variants: PC

Samples 0 and 1 of a group are the header's two 12-bit values as signed 16-bit samples (the low 4 bits zero). Each
following sample n (2 - 31) is

`s[n] = clip16((d << (20 - k)) + s[n-1] * c0 + s[n-2] * c1 + 128 >> 8)`

with d the sample's nibble as a signed 4-bit value (-8 .. 7), k the group's shift, and (c0, c1) the coefficient set:
0 = (0, 0), 1 = (240, 0), 2 = (460, -208), 3 = (392, -220). clip16 clamps to -32768 .. 32767.

[test: xenolith:engines/frostbite/src/audio_tests.rs::frames_decode_as_the_reference] [test: xenolith:engines/frostbite/src/audio_tests.rs::decode_inverts_closely] [code: xenolith:engines/frostbite/src/audio.rs:283-301] [code: xenolith:engines/frostbite/src/audio.rs:56-58]
[doc: retired: bfbc2-console-convert/audio.py:91-93]

### XAS-ENC-1: The suite's encoder: least squared error per group

Status: **verified** · Variants: PC

The suite encodes each group on its own: the first two samples rounded to 12 bits, then the coefficient set and the
shift with the least squared error over the group, each nibble rounded to nearest (half to even), choosing among each
set's needed shift (the least m with residual <= 7 * 2^m) and its finer / coarser neighbours, the first in order on a
tie. This is the same result as trying all 64 (set, shift) pairs. It is the suite's choice, not DICE's encoder; the
game decodes any valid frame.

[data: 41.6 dB SNR on the end credits' music, about 20 - 25 dB on noise-like high-frequency effects (audio.py); every sound of BFBC2's Xbox copy (1,680 Waves) and BF1943 (2,750) gives the retired NumPy reference's bytes (BENCHMARKS E3a, F-round goldens)]
[test: xenolith:engines/frostbite/src/audio_tests.rs::groups_as_the_reference_on_extremes] [test: xenolith:engines/frostbite/src/audio_tests.rs::need_is_the_float_formula] [test: xenolith:engines/frostbite/src/audio_tests.rs::rint_is_half_to_even] [test: retired: bfbc2-console-convert/tests/test_audio_native.py::shift_rule] [code: xenolith:engines/frostbite/src/audio.rs:157-195]
[doc: retired: bfbc2-console-convert/audio.py:97-100]

### XAS-BLK-1: DICE's block length

Status: **verified** · Variants: PC

In DICE's PC streams every audio block but the last holds 256 * ceil(rate / 1280) samples (76 frames a channel at 48
kHz, 70 at 44.1, 50 at 32, 38 at 24, 36 at 22.05, 18 at 11.025 kHz); the last block holds the rest in whole frames, and
is empty (0 samples) when the count is a multiple of the block length; then the end block. The suite's writer cuts
blocks the same way.

[data: all 1,846 PC in-memory EA-XAS streams follow this layout; 3 end with an empty block]
[test: xenolith:engines/frostbite/src/audioframe.rs::blocks_of_dice] [test: retired: bfbc2-console-convert/tests/test_audio.py::dice_layout] [code: xenolith:engines/frostbite/src/audioframe.rs:147-181]
[doc: retired: bfbc2-console-convert/audio.py:94-96]

### XAS-BLK-2: A sound's frames cover whole frames; the sample word holds the true count

Status: **implemented** · Variants: PC

The suite encodes a sound of n samples per channel as ceil(n / 128) frames per channel, samples past the end
encoded as 0 (silence); DICE's blocks (XAS-BLK-1) are then cut from those frames, each block's u32 sample count the
samples it holds per channel, the last block the rest. The stream's sample word (WAVE-STR-1) holds the true total,
so the padding samples of the last frame are not played.

[code: xenolith:engines/frostbite/src/audio.rs:85-94] [code: xenolith:engines/frostbite/src/audio.rs:140] [code: xenolith:engines/frostbite/src/audioframe.rs:158-181]
[inferred: that the game stops at the sample count rather than the frame end is assumed from DICE's own last blocks, which are cut the same way]

## Impulse responses (`ImpulseResponse`)

### IR-HDR-1: A big-endian `irf1` header and FFT partitions

Status: **observed** · Variants: PC

The convolution reverb's impulse responses are `ImpulseResponse` resources under `Sound/Impulse_Responses/` (5
distinct: canyon, forest, urban, indoor large and small; their partitions are `Audio.IrAsset` with `LengthInSeconds`,
`Normalize`, `FrequencyCut`, `RemixToQuad`, and `ReverbAsset` / `ReverbSettingsAsset` pick them). Unlike every other
PC resource the file is **big-endian**:

| Offset | Type | Content |
|---|---|---|
| 0 | 4 bytes | `irf1` |
| 4 | u32 | 1 (a version) |
| 8 | u32 | channels: 2 |
| 12 | u32 | the response's length in frames |
| 16 | u32 | the sample rate: 48,000 |
| 20, 24 | 2 x u32 | the partition length: 1,024 (twice) |
| 28 | u32 | the FFT size: 2,048 |
| 32 | u32 | 1 |
| 36 | 3 x u32 | no reader (IR-PART-1; the second and third the same in all five files) |
| 48 | | ceil(frames / 1,024) partitions of 32 + 2,048 x 2 channels x 2 bytes |

The file ends exactly after the last partition. A partition is two channel blocks, each a 16-byte head (a block scale) and the
channel's spectrum (IR-PART-1).

[test: retired: core/tests/test_spec_probes.py::resources]
[data: spec/probes/resources.py on DICE's bundles, 2026-11-23: 5 distinct ImpulseResponse entries (17 live): header irf1, 1, 2 channels, 48,000 Hz, 1,024, 1,024, 2,048, 1 in all; 48 + partitions x 8,224 = size in 5 of 5]
[exe: BFBC2Game.exe typeinfo record `ImpulseResponse` (module Audio, 20 bytes) at 0x1C0E804; settings and fields `ReverbIR`, `ReverbArea`, `SoundAreaReverbs`]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### IR-PART-1: A partition is two channel blocks: a block-scale head and 1,024 spectrum bins

Status: **observed** · Variants: PC

Each 8,224-byte partition (IR-HDR-1) is two blocks of 4,112 bytes, one per channel: a 16-byte head - a big-endian u16
2^k - 1 (k 10 - 15) and 14 zero bytes - then 1,024 big-endian int16 pairs. The pairs are read as the (real,
imaginary) bins of the partition's 2,048-point real FFT: the first bin's imaginary value is 0 in every block, as a
real signal's DC bin is. The u16 is a block scale (block floating point): every block whose scale is below 32,767 has
its largest value above 16,383, i.e. its values were shifted up to fill the 16-bit range (inferred: a bin is value x
(scale + 1) / 32,768). The header's three words at 36 have no reader: the second and third are the same in all five
files and the first differs (inferred: values left by the authoring tool). On PC the loader keeps the file as one
blob (object +0x0C, its size +0x10) and no reader of its insides was found: no `irf1` compare and no byte swap in the
sound module's code. A converter can copy the file; one that makes a new response must write this form.

[test: retired: core/tests/test_spec_probes.py::resources]
[test: retired: core/tests/test_spec_probes.py::run_time]
[data: spec/probes/resources.py on DICE's bundles, 2026-11-27: 518 channel blocks in 5 files; head = (2^k - 1, 14 zero bytes) in 518; first bin's imaginary 0 in 518; scales 32,767 x 308, 16,383 x 85, 8,191 x 59, 4,095 x 44, 2,047 x 17, 1,023 x 5; peak above 16,383 in 210 of the 210 blocks scaled below 32,767]
[exe: BFBC2Game.exe factory vtable 0x14B2288 (type 0xFC8CD0, load 0xFD2260): a 20-byte object (vtable 0x14B1EF0), the whole file read into a 16-aligned buffer (+0x0C) of the stream's size (+0x10); load requests 0xFCA9E0 and the reverb table 0xFDC5D6 - 0xFDC63C]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

## Open questions

- The impulse responses' reader on PC (none found, IR-PART-1), the exact meaning of the block scale and of the
  header's words at 36.
- The Wave header's flags and id (word 0x00) and word 0x14: what the engine uses them for.
- The stream-information blob (per platform), and how the game seeks in streamed sounds.
- EALayer3 (codecs 5 - 7): the suite neither reads nor writes it; streamed PC sounds stay as DICE's.
- Whether the game accepts EA-XAS with other block lengths than DICE's (the suite always writes DICE's).
- The Xbox 360's streaming bundles (not in the unpacked console files): their framing is assumed to be BFBC2 PC's SPS.
- The Wave resource's relation to its DBX sound graph (which `Wave` a sound asset plays, voice-over events):
  layer 3, sound.
