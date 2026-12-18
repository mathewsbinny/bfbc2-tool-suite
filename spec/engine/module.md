# OPFOR's game module: every patch point in BFBC2Game.exe

Project OPFOR BFBC2's game module (`opfor.dll`, loaded through a `dinput8.dll` proxy: `opfor@5d0feba23202:src/dll/`) changes the
running `BFBC2Game.exe` at fixed addresses: trampoline hooks, byte patches, call-site redirects, vtable and import
slots. This file lists every address the module's source uses, what it changes and why, and how the module checks
it is patching the executable it was written for. Written by round SPG2 (2026-11-22) from a read of all of `src/dll`
(OPFOR at commit 55eeeb6); line numbers are that commit's. Everything here is **implemented** (the module relies on
it and runs in game) unless a rule says otherwise; the module's C++ rule tests (`src/dll/tests/*_test.cpp`,
`int main()` programs) cannot be cited as `[test: ...]`. What the patched features do is specified elsewhere:
the offline host [network.md](network.md), the career [persistence.md](persistence.md), bots [ai.md](ai.md) and
[bot_ai.md](bot_ai.md), the menus [menus.md](menus.md), Onslaught [onslaught.md](onslaught.md), the crashes
[crashes.md](crashes.md).

Addresses are virtual addresses in the image (base 0x400000). Ini keys are `game\opfor.ini` `[section] key=default`.

## 1. The executable and the patch machinery

### MOD-EXE-1: Every address was read on PC client build 795745; only signatures check it at run time

Status: **implemented** · Variants: PC

All addresses are those of `BFBC2Game.exe` PC client build 795745 (file version 1.0.1.0; the retail install, OPFOR's
`game\` copy and Napisal's install are the same file). The module checks no version, size, timestamp or checksum: it
refuses to patch unless the process image is `BFBC2Game.exe` at base 0x400000 and 21 eight-byte signatures (the
functions the offline host and the menus call) match; any mismatch logs `SIGNATURE MISMATCH` and nothing is patched.
The import-table patches of the network guard and the user-data redirect are made earlier, in `DllMain`, and need only
the image check.

[code: opfor@5d0feba23202:src/dll/bc2.h:1]
[code: opfor@5d0feba23202:src/dll/bc2.h:136-158]
[code: opfor@5d0feba23202:src/dll/opfor.cpp:162-188]
[code: opfor@5d0feba23202:src/dll/opfor.cpp:370]
[doc: private:opfor-research/research/BFBC2_DECOMP_RESEARCH.md:17-18]

### MOD-HOOK-1: A hook is a 5 - 27 byte jump to a 32-byte trampoline, after its bytes are checked

Status: **implemented** · Variants: PC

`InstallHook` takes a target, its expected original bytes (whole position-independent instructions, 5 - 27 bytes),
compares them, allocates a 32-byte executable trampoline holding the original bytes and a jump back, and writes
`E9 rel32` plus `90` padding over the target. Bytes that differ: the hook is not installed (logged) and the module's
feature is skipped. The start-request hook of the offline host is hand-rolled the same way (6-byte prologue); the 51
diagnostic probes use 64-byte `pushad` stubs that call the probe and run the relocated bytes.

[code: opfor@5d0feba23202:src/dll/hook.cpp:236-265]
[code: opfor@5d0feba23202:src/dll/hook.h:43-49]
[code: opfor@5d0feba23202:src/dll/opfor.cpp:306-335]
[code: opfor@5d0feba23202:src/dll/probes.cpp:821-850]

### MOD-HOOK-2: Patches are committed together, with the game's other threads suspended

Status: **implemented** · Variants: PC

The start-up patches are queued (at most 256 writes of at most 32 bytes, the original bytes recorded when queued) and
committed at once: every other thread suspended, a thread whose instruction pointer lies inside a patched range let
run 1 ms at a time (up to 20 tries), the bytes compared again, then written with `VirtualProtect` and
`FlushInstructionCache`. All or nothing: changed bytes or a thread stuck in a range writes none of them. Writes after
start-up (the stats listener's vtable slot, the prompts' platform string) are immediate.

[code: opfor@5d0feba23202:src/dll/hook.cpp:87-138]
[code: opfor@5d0feba23202:src/dll/hook.cpp:140-234]
[code: opfor@5d0feba23202:src/dll/hook.h:30-32]

### MOD-HOOK-3: What is checked before writing, and what is not

Status: **implemented** · Variants: PC

Checked: every trampoline hook (MOD-HOOK-1); every byte patch (its original bytes, skipped on a mismatch); the four
fixed vtable slots (their current value must be the expected function); the "conquest" literal the mode-name hook
relies on; each probe. Not checked: levelfix's four import slots (read and replaced), the persistence stats
listener's run-time vtable slot, the network and user-data import slots (matched by the resolved function's address,
not by place).

[code: opfor@5d0feba23202:src/dll/patches.cpp:43-46]
[code: opfor@5d0feba23202:src/dll/profile.cpp:122-127]
[code: opfor@5d0feba23202:src/dll/boatrelease.cpp:155-160]
[code: opfor@5d0feba23202:src/dll/levelfix.cpp:801-805]
[code: opfor@5d0feba23202:src/dll/levelfix.cpp:848-853]
[code: opfor@5d0feba23202:src/dll/persistence.cpp:210-225]
[code: opfor@5d0feba23202:src/dll/net.cpp:336-337]

### MOD-CNT-1: 221 addresses in 27 files

Status: **observed** · Variants: PC

The module uses 221 distinct addresses: 92 hooked entry points (42 trampoline hooks, 51 probe stubs, one address in
both), 15 byte-patch sites, 4 call-site redirects (0x956C2F, 0x95178F, 0x81ADA8, 0x7283CB), 9 fixed data-slot writes
(vtable slots 0x142B774, 0x1433B3C, 0x1429784, 0x14A83A8; import slots 0x1405504, 0x1405274, 0x140533C, 0x1405908;
the global 0x18947D4) and one run-time vtable slot: about 120 write sites. The other ~101 are functions it calls,
globals it reads, bytes it only verifies and return addresses it compares. Per file: probes 54, bc2.h 25, gamemode 24,
levelfix 23, server_browser 22, navgen 18, persistence 16, input 16, stats_screens 13, profile 12, navquery 11, the
rest 1 - 9 (horn, padaimer, captureprobe, net, userdata, dinput8_proxy: none fixed).

[data: a read of every file of opfor@5d0feba23202:src/dll, round SPG2 2026-11-22: addresses the code uses (patched, hooked, called, read or verified), comment-only mentions excluded (about 358 distinct hex values counting comments)]

## 2. The patch points by feature

Each table row: the address, the kind (hook: trampoline; patch: bytes, original -> new; redirect: a call's target;
slot: a vtable or import entry), what it is, and the gate when it is not always on. The source line is in the rule's
evidence.

### MOD-HOST-1: The offline host and the shared engine calls

Status: **implemented** · Variants: PC

| Address | Kind | What, why |
|---|---|---|
| 0x951E00 | hook | `UiManager::processStartRequests`: the offline multiplayer host, the `[dev]` level / autostart / F9 trigger, the Pacific War and Onslaught level start |
| 0x956E10, 0x75DF60, 0x75EAB0 | calls | queue a start request (as the `hostMultiplayerLocal` handler at 0x77BEC3 does), its constructor and destructor |
| 0x4014C0, 0x425080, 0x401470 | calls | the engine's string assign (C string, string) and destructor, everywhere |
| 0x19A4CA8 | global | the UI manager (+0x82CD0 the start-request queue) |
| 0x920360, 0x588910, 0x588940, 0x9299B0, 0xF7C600, 0x12FBB40, 0x929A70 | calls | menu events: acquire, add string / value, queue, make bool / string, send |
| 0x54AF2C (to 0x54AF42) | patch, 22 bytes -> `E9` to a stub + 17 x `90` | `Session::createClient`'s transport choice: with the local flag (+0xD4) the in-memory link (mode 0). `[patches] local_inmemory_transport=1` |

[code: opfor@5d0feba23202:src/dll/bc2.h:15-27]
[code: bfo:crates/opfor-host/src/hooks.rs:17]
[code: opfor@5d0feba23202:src/dll/bc2.h:96-108]
[code: opfor@5d0feba23202:src/dll/opfor.cpp:192-211]
[code: opfor@5d0feba23202:src/dll/patches.cpp:30-72]
[code: opfor@5d0feba23202:src/dll/patches.cpp:145-149]
[doc: private:opfor-research/research/BFBC2_DECOMP_RESEARCH.md:93-98]

### MOD-PATCH-1: Vietnam without sign-in, and scoring with fewer than four players

Status: **implemented** · Variants: PC

| Address | Kind | What, why |
|---|---|---|
| 0x75FCC9 | patch `75 16` -> `EB 23` | the game-mod switch's sign-in gate (in 0x75FCB0) jumps straight to the switch: Vietnam offline. `[patches] vietnam=0` |
| 0x75FE35 | patch `75 10` -> `EB 10` | skips the `showNamRedeemPopup` event. Same gate |
| 0x865F36, 0x86FD12, 0x842E6A, 0x842E9A, 0x83B591 | patch `83 F8 04 73` -> `83 F8 00 73` at each | the "fewer than 4 players: no scoring / stats" tests (`call 0x53F430; cmp eax, 4; jae`); all five or none. `[patches] offline_scoring=1` |

[code: opfor@5d0feba23202:src/dll/patches.cpp:91-108]
[code: bfo:crates/opfor-host/src/hooks.rs:52-58] [code: bfo:crates/opfor-host/src/hooks.rs:686-697]
[doc: retired: bfo:docs/research/opfor/WW2_THIRD_MODE.md:29]
[doc: retired: bfo:docs/research/opfor/WW2_AWARDS_COMPARISON_2026-11-15.md:239]

### MOD-MODE-1: The Pacific War as a third game mod

Status: **implemented** · Variants: PC

All gated by `[gamemode] pacific_war=1`, and all after the first row only if that row's hook went in.

| Address | Kind | What, why |
|---|---|---|
| 0x75FCB0 | hook, 8 bytes | the game-mod setter: mode 3 (or 2) becomes engine mod 1 plus OPFOR's Pacific flag; 0x77D87F (the return address after 0x77D87A) tells the menu's call from a replay's |
| 0x75FDB7 | patch, 10 bytes | the `BFBC2Nam` label pushes point at OPFOR's label (`BFBC2Nam` or `BFBC2143`) |
| 0x8FF330 | hook, 6 bytes | the level-mod parser: a `PACIFIC` level is parsed as Vietnam |
| 0x921CF7 (checks 0x921E01, continues at 0x921E29) | hook, 6 bytes | the minimap's combat-area second quad, skipped on Pacific levels (`[debug] map_overlay_bypass=1`) |
| 0x921CDB (checks 0xF82BC0, 0x9214B4; global 0x1572B18) | hook, 6 bytes | the minimap image quad: Wake's ocean shader state (`[debug] map_ocean=1`) |
| 0x751BC9, 0x7776F1 | patch, 5 bytes each | `mov eax, nam_GameTips` (0x142ADCC) -> OPFOR's tips name: the death and loading screens' tips (marker file `ww2_common\loader-00.fbrb.opfor-tips`) |
| 0x75AEB3 | patch, 4 bytes (22 verified from 0x75AEA1) | the menu config push (`nam_menuConfig`) -> OPFOR's: Pacific menu music (marker `mainmenu-00.fbrb.opfor-pacific-music`) |
| 0xF909C0 | hook, 6 bytes | the HUD's play-sound-by-name: BF1943's award stings (marker `ingame-00.fbrb.opfor-stings`) |
| 0x142B774 | slot | the HUD rank-call vtable (0x142B764) slot 4, only if it holds 0x73EB90 with its bytes: the rank-up sting |
| 0xF7C5D0 | call | make an int menu value (`opforPacific`, `opforGameMod`) |
| 0xF88510, 0xF9C9E0 | hooks | HUD icon lookup and icon-set load: diagnostics only (`[debug] icon_probe=0`), installed even without the Pacific War |

[code: opfor@5d0feba23202:src/dll/gamemode.cpp:47-58]
[code: bfo:crates/opfor-host/src/eras/pacific.rs:26-30]
[code: opfor@5d0feba23202:src/dll/gamemode.cpp:233-260]
[code: opfor@5d0feba23202:src/dll/gamemode.cpp:291-303]
[code: bfo:crates/opfor-host/src/eras/pacific.rs:39-43]
[code: opfor@5d0feba23202:src/dll/gamemode.cpp:462-512]
[code: opfor@5d0feba23202:src/dll/gamemode.cpp:636-711]
[doc: retired: bfo:docs/research/opfor/WW2_THIRD_MODE.md:24-75]

### MOD-BRWS-1: The offline server browser and the mode names

Status: **implemented** · Variants: PC

| Address | Kind | What, why |
|---|---|---|
| 0x77BC10 | hook, 6 bytes `81 EC 08 0A 00 00` | the main-menu dispatcher: the offline server list, joins, Onslaught, the profile and redeem commands |
| 0x92A160 | hook, 10 bytes (installed with the first per-frame callback) | the UI manager's flag update: the module's per-frame callback (input, browser, stats, prompts, Onslaught HUD) |
| 0x956C61 | patch, 6 bytes `53 E8 59 59 62 00` -> a jump to a stub | a server row's mode text: "ONSLAUGHT", "AIR SUPERIORITY" |
| 0x956C2F | redirect from 0x9293C0 | a row's mode name: Conquest and Air Superiority share CONQUEST |
| 0x95178F | redirect from 0x6E8650 | the level catalogue keeps level names without a digit (the WW2 levels) |
| 0x9421F0 | hook, 6 bytes | the `multiplayerMaps` builder: Onslaught records, Pacific / Vietnam order |
| 0x5ECF60, 0x5ED370, 0x951480, 0x956A80, 0x958BF0, 0x42C300 | calls | server record, level catalogue, server rows, tree walk |

[code: bfo:crates/opfor-host/src/hooks.rs:48-49]
[code: opfor@5d0feba23202:src/dll/server_browser.cpp:377-416]
[code: opfor@5d0feba23202:src/dll/server_browser.cpp:429-491]
[code: bfo:crates/opfor-host/src/server_browser.rs:937-938]
[code: opfor@5d0feba23202:src/dll/server_browser.cpp:787-808]
[code: opfor@5d0feba23202:src/dll/ui_frame.cpp:15-35]

### MOD-FIX-1: Engine guards for levels built from other builds' data

Status: **implemented** · Variants: PC

Always on: the console Onslaught ports and the WW2 levels reach engine paths DICE's data never did.

| Address | Kind | Guards |
|---|---|---|
| 0x8F4720 | hook, 6 bytes | static-model-group part set-up: a member with no physics part is skipped (Nelson Bay's null) |
| 0x4304D0 | hook, 6 bytes, only if 0x142ABD8 reads "conquest" | string compare: "onslaught" and "airsuperiority" compare equal to "conquest" (the flag HUD, the loading text: ONS-MODE-3) |
| 0x577390 | hook, 6 bytes | the AI sphere query: a fault inside (0x56C4E0) skips the query |
| 0x4EB4B0 | hook, 8 bytes | the reference reader: a reference with no `ref` attribute reads as null (crash 0x4EB538) |
| 0x5DEB30 | hook, 6 bytes | kit lookup: a null key from 0x7785D7 or 0x752456 gets an empty entry (Wake kits) |
| 0x6EA340 | hook, 7 bytes | the voice-over walk: a null object, or a blueprint with no object, is skipped (crash 0x6EA3F0) |
| 0x9BC68E, 0x9BC661 | hooks, 5 bytes | texture binding (pixel / vertex shader resources): slots holding dead views are emptied (Wake's spawn crash) |
| 0x5A5A00, 0x4AAB60, 0x6DC280 | hooks | log a fault (mesh asset 0x5A5A61, partition load 0x49EDF4, team kit without a soldier) and let it proceed |
| 0x1405504, 0x1405274, 0x140533C, 0x1405908 | import slots | `exit`, `ExitProcess`, `OutputDebugStringA`, `MessageBoxA`: logged with their callers |

A vectored exception handler logs every access violation with its instruction pointer in 0x401000 - 0x1400000,
with detail for 0x6EFCA4 (Md5Buffer), 0xAB4E58 and 0xFF2AC2.

[code: opfor@5d0feba23202:src/dll/levelfix.cpp:32-94]
[code: bfo:crates/opfor-host/src/levelfix/diag.rs:62-63]
[code: opfor@5d0feba23202:src/dll/levelfix.cpp:254-279]
[code: opfor@5d0feba23202:src/dll/levelfix.cpp:323-393]
[code: opfor@5d0feba23202:src/dll/levelfix.cpp:492-616]
[code: bfo:crates/opfor-host/src/levelfix/render.rs:21-23] [code: bfo:crates/opfor-host/src/levelfix/render.rs:100-102]
[code: opfor@5d0feba23202:src/dll/levelfix.cpp:812-854]

### MOD-IN-1: Controller input and on-screen prompts

Status: **implemented** · Variants: PC

| Address | Kind | What, why |
|---|---|---|
| 0x7CC4A0 | hook, 6 bytes | the global pad update: XInput in the console layout (`[input] xinput_pad=1`, XInput present); its only caller returns to 0x7D2509 |
| 0x7CC820, 0x7CC840 | hooks, 6 bytes | the joystick yaw / pitch scale setters (calls from 0x7C4790 - 0x7C4894 only); 0x80D0C0 reads `Sensitivity3/4/5` |
| 0xF82020, 0xF82050, 0x1BE9C5C | calls, global | Apt key input and mouse, the current Apt target: the pad in the menus (`[input] menu_pad=1`) |
| 0x95B7D4 | patch, 4 bytes (the push of "Win32") | the button-prompt platform string, switched to "Xenon" at run time (`[input] prompts=auto`) |
| 0x59F6C0, 0x758800 | hooks, 6 bytes | the interaction-prompt and hint key names |
| 0x81ADA8 | redirect from 0x7ED7A0 | the client input frame's restriction call: the landing gear, the boat release and the tank horn (entry input 35) share it |

[code: opfor@5d0feba23202:src/dll/input.cpp:61-63]
[code: opfor@5d0feba23202:src/dll/input.cpp:211-252]
[code: opfor@5d0feba23202:src/dll/input.cpp:930-986]
[code: opfor@5d0feba23202:src/dll/prompts.cpp:47-63]
[code: opfor@5d0feba23202:src/dll/prompts.cpp:169-194]
[code: opfor@5d0feba23202:src/dll/inputframe.cpp:19-59]
[doc: retired: bfo:docs/plans/opfor/CONTROLLER_PLAN.md:79-104]

### MOD-WW2-1: The WW2 gameplay patches

Status: **implemented** · Variants: PC, BF1943

| Address | Kind | What, why | Gate |
|---|---|---|---|
| 0x729C90, with 0x7283CB redirected from 0x6E0F50 | hook, 6 bytes; redirect | the damage-area trigger's handler: repair stations | `[gamemode] repair_stations=1` |
| 0x59E190 | hook, 7 bytes (or a probe observer when the probes hold it) | the per-frame AI update: the landing gear's ground-height probe (0x610A20, 0x189037C, 0xB145C0) | `[gamemode] landing_gear=1` |
| 0x1429784 (vtable 0x14296D0 slot 45), only if it holds 0x72BCA0 | slot | the vehicle spawner's update: the landing craft's cradle release (raises OnOccupantInputTriggered through 0x1002950) | `[gamemode] boat_release=1` |
| (0x81ADA8, MOD-IN-1) | | the tank horn on entry input 35 | `[gamemode] tank_horn=1` |
| 0x637770 | hook, 6 bytes | the voice-over event raise: the multikill call-out | always |
| 0x636010 | hook, 6 bytes | the voice-over matcher: diagnostics | `[debug] vo_probe=0` |

[code: opfor@5d0feba23202:src/dll/repair.cpp:33-37]
[code: opfor@5d0feba23202:src/dll/repair.cpp:147-163]
[code: opfor@5d0feba23202:src/dll/gear.cpp:41-48]
[code: opfor@5d0feba23202:src/dll/gear.cpp:192-216]
[code: opfor@5d0feba23202:src/dll/boatrelease.cpp:34-38]
[code: opfor@5d0feba23202:src/dll/boatrelease.cpp:148-166]
[code: opfor@5d0feba23202:src/dll/horn.cpp:46-60]
[code: opfor@5d0feba23202:src/dll/voprobe.cpp:29-33]
[code: opfor@5d0feba23202:src/dll/voprobe.cpp:113-121]
[doc: private:opfor-research/research/WW2_REPAIR_STATIONS_LANDING_GEAR_RE_2026-11-14.md:186]

### MOD-PERS-1: The offline career, the profile and the stats screens

Status: **implemented** · Variants: PC

| Address | Kind | What, why |
|---|---|---|
| 0x8639D0 | hook, 6 bytes | `Unlocks::compute`: unlocks from the local stats |
| 0x8527D0 | hook, 8 bytes | `Unlocks::applyLicenses`: licences offline (`[patches] vietnam`, profile.ini `[unlocks]`) |
| listener vtable + 0x20 (through 0x1566B68) | run-time slot, at the first join | the stats commit: `stats.txt` |
| 0x1566B64, 0x848AC0, 0x7D26C0, 0x7D6BF0, 0x7E9960, 0x420DB0 | global, calls | the stats service, find, get / set, constructor, the game's allocator |
| 0x1433B3C, only if it holds 0x841930 | slot | the offline identity: the profile's name instead of "Human player" |
| 0x55DFB0 | hook, 6 bytes | `Client::sendJoin`: name and clan tag (0x59EDD0; the online singleton 0x15713D8, +0x54 the profile) |
| 0x76EC30 | hook, 6 bytes | the main menu's extern getter: My Stats, Weapons & Gadgets, `opforPacific` (`[stats] screens=1`) |
| 0x92AB10 and the menu-event calls | calls | the Onslaught stopwatch's HUD events (ONS-END-1) |

[code: opfor@5d0feba23202:src/dll/persistence.cpp:48-57]
[code: opfor@5d0feba23202:src/dll/persistence.cpp:210-225]
[code: opfor@5d0feba23202:src/dll/persistence.cpp:517-520]
[code: bfo:crates/opfor-host/src/profile.rs:20-21] [code: bfo:crates/opfor-host/src/profile.rs:207-216] [code: bfo:crates/opfor-host/src/profile.rs:223-245]
[code: opfor@5d0feba23202:src/dll/profile.cpp:217]
[code: opfor@5d0feba23202:src/dll/stats_screens.cpp:52-64]
[code: opfor@5d0feba23202:src/dll/stats_screens.cpp:632-640]
[code: opfor@5d0feba23202:src/dll/onslaught_hud.cpp:48-75]
[doc: private:opfor-research/research/BFBC2_DECOMP_RESEARCH.md:174-185]

### MOD-DEV-1: Diagnostics and AI research, off by default

Status: **implemented** · Variants: PC

`[debug] probes=1` installs 51 entry probes (session and join states, the server level load, AI start-up and the
`HasAI` test, the Kynapse world, the pathfinder's stages, node lookups and the sector-offset loads 0xF20AD2 -
0xF20BB0); each logs its hits and is skipped alone if its bytes differ. On top of them: `[dev] force_ai` (writes
level + 0x3AE = 1 at 0x5958F0 / 0x575046: bots on stock maps), `[dev] sector_offsets=X,Z` (rewrites the loaded
offsets at 0xF20B48 / 0xF20BB0), the pathfinder counters, `[dev] navgen` (the Kynapse world limit 1 -> 2 by the byte at
0xF025EF; the generator's file capture hooks 0xEAA920 / 0xE955D0; the point-query slot 0x14A83A8), `[dev] navquery`,
`[dev] navsample` (hook 0xB0D370), `[debug] kill_probe` (hooks 0x870070, 0x86DC90, 0x86C070, 0x86BE20) and
`[debug] capture_probe` (hardware breakpoints, no fixed address). None of these is on in a play install.

[code: opfor@5d0feba23202:src/dll/probes.cpp:71-218]
[code: bfo:crates/opfor-bots/src/ai_runtime.rs:20-25] [code: bfo:crates/opfor-bots/src/ai_runtime.rs:229-282]
[code: bfo:crates/opfor-bots/src/ai_runtime.rs:27-33] [code: bfo:crates/opfor-bots/src/ai_runtime.rs:284-320]
[code: opfor@5d0feba23202:src/dll/navgen.cpp:396-421]
[code: opfor@5d0feba23202:src/dll/navsample.cpp:349-398]
[code: bfo:crates/opfor-host/src/probes.rs:14-22] [code: bfo:crates/opfor-host/src/probes.rs:188-261]

### MOD-IMP-1: The network guard and the user-data redirect patch imports by function

Status: **implemented** · Variants: PC

In `DllMain`, before the signature check, the module walks the executable's import descriptors and replaces, by the
resolved function's address, Winsock (15 functions), WinHTTP (2), `IcmpSendEcho2`, `Netbios` and `GetProcAddress`
(the network guard: loopback only, NET-*), and Shell32 (3), Kernel32 (17), Advapi32 (7) and `FindWindowA` (user data,
registry and mutex names redirected; `[paths] userdata=shared` makes it trace-only). No fixed address.

[code: opfor@5d0feba23202:src/dll/net.cpp:321-349]
[code: opfor@5d0feba23202:src/dll/net.cpp:400-426]
[code: opfor@5d0feba23202:src/dll/userdata.cpp:416-457]
[code: opfor@5d0feba23202:src/dll/opfor.cpp:391-396]

## 3. The patch-site table (round HK0)

Round HK0 (2026-11-27) audited every guard, hook, patch and probe battlefield-opfor's host (`OPFOREngine.exe`, which
maps the exe itself as `engine\frostbite.bin`) applies, and every OPFOR site it lacks, against the executable and the
private decompiled database DC0. The result is one table, [patch_sites/](patch_sites/): a TOML file per family, one
`[[site]]` record per site. It is the single source of truth for where the host patches the engine: the host's
constants are checked against it (MOD-SITE-4), and each record links its trail article in battlefield-opfor's
developer reference (`docs/dev/reference/host-patches/`; a deleted page's trail reads `retired: <old trail>`). Addresses and plain facts only, never decompiled code.

### MOD-SITE-1: One record per patch site, with its bytes, function, owner, gate and verdict

Status: **observed** · Variants: PC

A record holds: `id` (`<family prefix>.<module>.<name>`, unique), the `address` (or `addresses` for one change made at
several identical sites, or `where` for a site with no exe address: a host import slot, a run-time vtable slot, host
code), `length`, `kind` (detour, guard, byte_patch, call_redirect, iat, vtable_slot, data_write, probe, scanner,
engine_call), `family` (network, userdata, era-menus, levelfix, persistence, input, ww2, onslaught, probes,
host-core), `status` (applied, inert, opfor-only, planned, retired), `era` (all, console, bfbc1, bf1943, dev) and the
`gate` in words, DC0's containing `function` with its size, whether the site is its start (`at_start`) and whether DC0
confirms it (`dc0`: confirmed, unconfirmed, none), the `original` bytes as upper-case hex, the `patch`, the
`convention` and what the hook must `preserve`, the `callers`, the owning `rules`, the `code` location in
battlefield-opfor (or OPFOR), the OPFOR equivalent, the `root_cause` class (data, engine, n/a, unknown) with the
`converter_fix` that would remove a data guard, a `better_hook`, the `issues`, and the audit's `verdict` (keep, fix,
move, replace, retire; for OPFOR-only sites port, superseded, not-needed, dev-only) with its `confidence`, and the
`trail` link. A vtable slot names the function it must hold (`holds`). The checks: every field known and typed, the
enumerations, ids unique, every rule defined, addresses inside the image, the bytes' count equal to `length`, no
decompiler auto-names, and no two applied write sites overlapping unless both records declare it (`overlaps`).

A site battlefield-opfor retires keeps its record: `status = "retired"`, a `retired` line saying when, in which
commit or round and why, and `superseded_by` naming the record that replaced it, if one did (round
PATCH-TABLE-SYNC). A `pending` line marks an applied site held out of bfo's vendored module until a decision
(MOD-SITE-4). The check: `retired` and `superseded_by` only on retired records, `superseded_by` naming a record,
`pending` only on applied ones.

HK0's table: 471 records in 16 files, 452 exe addresses. 416 are battlefield-opfor's (398 applied; 18 inert: the
legacy proxy `opfor-dll`'s code and network patches, which find nothing to patch under the host), 55 OPFOR-only.
PATCH-TABLE-SYNC (2026-12-12): 497 records in 17 files, 158 applied (none pending), 287 retired; 254 records bfo
retired by hand (2ce86a9, 753b270, badf9ee) and 2 it superseded under new ids became retired, and
`levelfix_bfo.toml` records the 21 level-fix sites bfo's host applies that HK0 never audited.

Since round PATCH-TABLE-SYNC `bc2tools patch-sites --check` runs these checks in Rust (CI's checks job runs it).

[code: rust/bc2-devtools/src/patch_sites.rs:383-581]
[test: rust/bc2-devtools/src/patch_sites.rs::the_schema_check_finds_each_kind_of_problem]
[test: rust/bc2-devtools/src/patch_sites.rs::the_suite_s_own_table_passes_the_check]
[code: retired: spec/probes/patch_sites.py:77-185]
[test: retired: tests/test_patch_sites.py::test_real_table]
[test: retired: tests/test_patch_sites.py::test_schema]
[test: retired: tests/test_patch_sites.py::test_overlaps]
[data: spec/engine/patch_sites/*.toml, round HK0 2026-11-27: 471 records, 2 declared overlaps (0x4CF9A2 + 7 covers the 0x4CF9A6 site; the prompts' push immediate written at start and at run time)]
[data: spec/engine/patch_sites/*.toml, round PATCH-TABLE-SYNC 2026-12-12: 497 records, bc2tools patch-sites --check: 0 problems, 1 declared overlap]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### MOD-SITE-2: Every record's original bytes and import slots match build 795745

Status: **observed** · Variants: PC

The probe reads the executable as the loader maps it (a section's tail past its raw data reads as zeros) and compares
each record's `original` at each of its addresses; an `iat` record's slot must be the exe's import slot of the DLL
and function it names (by name, or by ordinal when the exe imports it so), a record saying `not imported` must name
an import the exe lacks, and a `vtable_slot` must hold its `holds` value.

[code: retired: spec/probes/patch_sites.py:188-303]
[test: retired: tests/test_patch_sites.py::test_exe]
[data: HK0 run on frostbite.bin (the same file as OPFOR's game copy of BFBC2Game.exe, SHA-256 c603f686...): 386 records' original bytes matched, 35 import slots, 6 absent imports, 3 vtable slots; 0 differences]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### MOD-SITE-3: Every site's containing function is DC0's, or DC0 has none

Status: **observed** · Variants: PC

For every code site (detour, guard, byte patch, call redirect, probe, engine call) the probe finds DC0's function
containing the address: it must start at the record's `function`, with its size and its confirmed flag; a record
saying `dc0 = "none"` must be in no DC0 function. HK0: 385 sites in DC0 functions, of which one is a function DC0
does not confirm (0x4C8A70: nothing references it, so its guard never runs); 10 sites in no DC0 function at all
(0x775D1F, 0xAF7140, 0x78EDA0, 0x9C28A9, 0x53E5F7, 0x507F80, 0x870070, and the OPFOR-only 0x7CC840, 0xE955D0,
0x56A890): regions DC0 left as unanalysed bytes, where a boundary can only be read from the bytes.

[code: retired: spec/probes/patch_sites.py:306-336]
[test: retired: tests/test_patch_sites.py::test_dc0]
[data: HK0 run against DC0's index (98,130 functions): 385 functions matched, 10 sites outside, 1 unconfirmed]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### MOD-SITE-4: The host's source names every applied address; the table can be emitted as Rust

Status: **inferred** · Variants: PC

Given battlefield-opfor's checkout (`--bfo`; never found on its own, since the host's line numbers move with every
edit) the probe checks every applied record's `code` location exists and that the file
names the address (as `0x006E_A340`, `0x006EA340` or `0x6EA340`; `code_literal = false` where the address is
computed). `--rust <file>` writes the applied sites as a Rust table (`id`, `address`, `original`, `function`) for the
host to test its own constants against, so a wrong address or prologue fails a test instead of the game, and
`OTHER_APPLIED`, the applied sites whose bytes are only described (`original_note`), by address. Round HK1c vendors
it as battlefield-opfor's `crates/opfor-host/src/patch_sites.rs` (regenerated by
`crates/opfor-host/tools/regen_patch_sites.ps1`) and tests every `install_detour` / `patch_verified` /
`bytes_match` constant against it (`patch_sites_check`). HK0: 416 code locations found, 351 addresses named in their
file.

Since round CODE-BUGS1 `bc2tools patch-sites --rust <file>` (`rust/bc2-devtools/src/patch_sites.rs`) writes the Rust
table, line for line as the retired probe did, and battlefield-opfor's script calls it. A record with a `pending`
line (MOD-SITE-1) is left out.

Since round PATCH-TABLE-SYNC `bc2tools patch-sites --check --bfo <checkout>` also requires bfo's vendored
`patch_sites.rs` to be exactly what `--rust` writes from the table now: the same `SITES` and `OTHER_APPLIED` entries
with the same bytes and functions, in the same order (rustfmt's layout and the vendoring header aside). A guard bfo
retires or adds without the table, or a table edit bfo has not vendored, fails it; CI's checks job runs it against
bfo's main. The `code` locations are checked as the probe did, but a stale one is a note unless `--strict`: the
host's lines move with every edit (PATCH-TABLE-SYNC: 122 locations found, 69 addresses named, 40 stale, mostly files
moved since HK0).

[code: rust/bc2-devtools/src/patch_sites.rs:146-218]
[code: rust/bc2-devtools/src/patch_sites.rs:583-762]
[test: rust/bc2-devtools/src/patch_sites.rs::the_module_is_the_retired_probe_s_output]
[test: rust/bc2-devtools/src/patch_sites.rs::the_vendored_module_must_be_the_table_s]
[test: rust/bc2-devtools/src/patch_sites.rs::code_locations_are_stale_notes_unless_strict]
[code: retired: spec/probes/patch_sites.py:339-395]
[test: retired: tests/test_patch_sites.py::test_bfo]
[test: retired: tests/test_patch_sites.py::test_rust_module]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from implemented; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### MOD-FIX-2: battlefield-opfor's level-fix guards: 275, nearly all over converted data

Status: **observed** · Variants: PC, BF1943

Beyond OPFOR's guards (MOD-FIX-1, five of which it shares) battlefield-opfor's host carries 275 level-fix records
(`levelfix/`: vo 148, havok 53, net 32, trie 28, render 10, ui 2, the pointer helpers and the frame-based fault
helper). They are installed once at host start from the start mode: 7 in every era (the static-model-group part
set-up, the voice-over walk, the two texture bindings, the string compare, the helpers), 29 on BF1943 and BFBC1, 239
on BFBC1 alone (most added on 2026-11-26 while bringing up BFBC1's first single-player level). HK0 reads 246 as caused
by our converted data (null references DICE's data never leaves: the BFBC1 soldiers' character physics, AI settings
sub-objects, Havok packfiles the port leaves unconverted, unresolved mesh, blueprint and shader-database references,
texture handles never resolved), 6 as engine fragility, 20 unknown. Verdicts: 203 retire once the named converter
fix is proven, 47 fix, 15 replace, 10 keep. None of them counts its hits, so none can yet be retired with evidence.

[data: round HK0 audit, 2026-11-27: spec/engine/patch_sites/levelfix_*.toml, 275 records; root causes read from DC0's callers]
[exe: 0x8F4720, 0x6EA340, 0x9BC68E, 0x9BC661, 0x4304D0 (every era); 0x4BCBE0 - 0x4CF9A6 (the trie guards, BF1943 and BFBC1); 0xB110E0 (the BFBC1 character constructor the character-physics guards follow)]

### MOD-BFO-1: Sites only battlefield-opfor's host has: the mapping, the TLS index, import overrides, the Present slot

Status: **observed** · Variants: PC

The host maps the exe at 0x400000 itself and writes 0 to its TLS index (0x187AC7C), so the exe's TLS data shares the
host's block; it overrides imports the OPFOR module never touched (`OutputDebugStringA` 0x140533C, `SwitchToThread`
0x1405268, `_BinkOpen@8` 0x1405A64, `XInputGetState` 0x1405A5C, `CreateWindowExA` 0x14058AC and the VFS's file
functions 0x14052EC, 0x1405154, 0x14052A4), reads the display adapter's mode list (0x1572A60), writes the swap
chain's Present slot at run time, and for the air raid builds the type map and the minimap selector. All are in the
table (families host-core, input, ww2).

[exe: 0x187AC7C TLS index; import slots 0x140533C, 0x1405268, 0x1405A64, 0x1405A5C, 0x14058AC, 0x14052EC, 0x1405154, 0x14052A4]
[data: round HK0 audit, 2026-11-27: spec/engine/patch_sites/host_core.toml, input.toml, ww2.toml]

## Open questions

- No run-time check ties the addresses to build 795745 beyond 21 signatures and the per-site bytes; a patched
  executable with those bytes intact but other code moved would be patched blindly. A whole-file hash check was never
  added.
- The persistence listener slot and levelfix's import slots are written without checking what they held
  (MOD-HOOK-3).
- The rank-up / award sting patch (MOD-MODE-1, 0xF909C0 / 0x142B774) has never been heard in game.
