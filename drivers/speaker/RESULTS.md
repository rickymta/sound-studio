# What was measured

2026-12-29, in the test machine of `README.md`: Windows 11 22H2 (22621), 4 processors, 4 GB, VMware Workstation, an emulated
HD Audio sound card that is not connected to the real computer. Driver Verifier was on with its standard checks.

**The computer around it was mostly not calm.** Other machines and builds ran, and 50 to 85 % of its 16 threads were busy. Only the
runs marked "calm" had it at 14 to 27 %, and up to 54 % in the last of them. The test program counts how often it was late itself; where that matters the count is given.

**No full hour of playing was completed.** `endurance.ps1 -Hold 3600` was stopped after about 44 minutes because the user decided that
it need not be that long. Nothing crashed, but the program only counts breaks at its end, so those numbers are lost. For its first
20 minutes a build and a search through the whole disk ran beside it. Five minutes on the calm computer were measured instead.

## The driver

| What                                                  | Result                                                                                                               |
| ----------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `build.ps1 -Analyze`, InfVerif                        | no warning, `INF is VALID`                                                                                           |
| `probe list`                                          | one speaker, "SoundStudio (Virtual Speaker)", with `OWN_SPEAKER`; no microphone                                      |
| `probe loopback`, volume 100 %, 50 %, mute            | level 0.5000 each time                                                                                               |
| `probe loopback 30`                                   | 0 breaks, clicks 19.9 ms in the middle, 15.2 to 31.8 ms; Windows reports 10 gaps, player late 39 times               |
| `probe loopback 300`, calm                            | 0 breaks, level 0.5000, no gap, clicks 20.4 ms in the middle, 18.2 to 30.1 ms; player late 386 times, 19 ms at worst |
| About 44 minutes of playing, stopped                  | no crash; breaks not known                                                                                           |
| `probe mixed 20`, two programs at once                | 0.2500 of each tone, 0 breaks                                                                                        |
| `probe buffers`, 16 bits and 24 in 32                 | from 1 byte to 4 GB asked for, 4,096 to 196,608 bytes given; 0 bytes and unknown formats refused                     |
| `probe controls`                                      | 2 channels, -96 to 0 dB in steps of 0.5 dB; Windows hears of a change of volume and of mute                          |
| `probe exclusive`                                     | refused with `AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED`                                                                  |
| 200 times opened and closed                           | no crash, 36 s                                                                                                       |
| 200 times installed and removed                       | no crash, 2,077 s; Verifier counts 204 loads and 204 unloads with the four before, and no failure                    |
| Sleep (S1) and wake while a program plays and records | 1.3 s of silence, then the sound comes back without opening again; 0 breaks in a new recording                       |
| Sleep (S1) and wake while SoundStudio plays           | it is on again and heard, and our speaker is the default                                                             |
| Sleep and wake with the screen locked                 | every loopback is silent, that of the emulated sound card as well; see below                                         |

A delay is the time from when the player hands a click to Windows, with at most two periods (20 ms) waiting, to when the recorder
gets it.

## The delay against VB-CABLE

Three runs of `latency-probe loopback --seconds 30`, SoundStudio not running:

|     | Middle  | Shortest | Longest | Breaks |
| --- | ------- | -------- | ------- | ------ |
| 1   | 21.0 ms | 12.5 ms  | 29.0 ms | 0      |
| 2   | 19.0 ms | 16.3 ms  | 21.6 ms | 0      |
| 3   | 21.1 ms | 17.1 ms  | 31.7 ms | 0      |

All 20 clicks arrived in each, and the level was 0.1000 at 100 %, at 50 %, muted, and after 3 s in which nobody played. On the
computer of the user the same program gave 72.5 ms (68.2 to 82.0) for CABLE Output, so the limit of the plan is about 77 ms. **Our
speaker is far below it, but these are two different computers.** VB-CABLE is not in the test machine and our driver is not on the
real one, so the two were never measured side by side.

## Setup

As an ordinary user, with `sound-driver.exe`, by hand:

| What                                                         | Result                                                            |
| ------------------------------------------------------------ | ----------------------------------------------------------------- |
| Install; the same version again                              | right; the speaker keeps its id                                   |
| Another version, with and without our speaker as the default | right; the speaker gets a new id, the real speaker is the default |
| Uninstall, with and without our speaker as the default       | right; the real speaker is the default                            |
| Install and uninstall while SoundStudio plays                | refused with exit code 1, nothing changed                         |
| SoundStudio killed                                           | the real speaker is the default again, and no guard is left       |
| Uninstall while another program plays into our speaker       | 3010, and it says to restart; see below                           |
| The device removed with `pnputil` while SoundStudio plays    | the same; the sound goes on until the restart                     |

**Removal while something plays is only finished by a restart.** `audiodg.exe`, the sound engine of Windows, holds the device and
stops the removal (event 225 of Kernel-PnP), 13 times out of 13. Nothing crashed. Until the restart the driver stays loaded, the
player goes on, and Windows still lists a speaker whose properties cannot be read (`0xE000020B`). After the restart the speaker and the package
were gone, and installing worked again. The microphone driver of DeckStudio behaves the same.

## SoundStudio and the breaks

`probe through` plays into our speaker while SoundStudio is on, and records it before SoundStudio (our speaker) and after it (the
real one). Twelve runs of 40 or 60 s in all:

- **The driver is not the cause.** Before SoundStudio there was no break in any run, also with the tone of 997 Hz.
- **Jumps without silence, every 3 to 22 s, come from the test machine.** Its emulated sound card plays at 43,700 to 47,400 Hz
  instead of 48,000, so 1 to 9 % too slow. SoundStudio follows a speaker by at most 0.5 %. The rest piles up, and when too much waits it drops it at
  once (`DriftResampler` in `crates/sound-dsp`). A simulation with that code and 47,236 Hz jumps every 12.8 s; the run at that speed
  had jumps 12.3 to 14.9 s apart. Real sound cards are off by far less than that, and up to 0.5 % the simulation has no jump.
- **Silences of 2.7 ms come with a busy computer.** That is one period of the real speaker that was not filled in time. A plain player
  with the same short period took turns with SoundStudio:

  | Computer | SoundStudio, in 40 s | Plain player, in 40 s |
  | -------- | -------------------- | --------------------- |
  | busy     | 9, 7, 26, 5, 1, 12   | 2, 0, 1, 0, 1, 3      |
  | calm     | 0, 1                 | 0, 0                  |

**Open:** on a busy computer SoundStudio misses more of those periods than the plain player. Two turns on the calm one are too few to say
that it never does there; the one silence was within 0.3 s of a pause of the machine. The likely reason, not proven, is that it has only two
short periods (5.3 ms) waiting, as the plain player has, but must mix in that time as well. The driver has no part in it.

The first two versions of the test were wrong and have been changed. `probe through` blamed SoundStudio for all of this. And the
tone was 1 kHz, of which a lost period of 10 ms is exactly ten waves, so that nobody would have seen it; it is 997 Hz now. Runs from before that,
among them those of the README until today and `latency-probe`, which still plays 1 kHz, only prove that there was no silence and no
other jump. Most runs of removal and sleep also used the old tone, where it does not matter.

## Silent after waking with a locked screen

After sleep with the screen locked, a loopback of our speaker and of the emulated sound card both give silence, also for programs
started afterwards. Locking alone does not do it, and neither does sleep without a locked screen. So it is Windows, not the driver.
For SoundStudio it would mean no music from waking until the user signs in. Whether the sound comes back at that moment was
not tried, as it needs the password. Nor is it known whether real computers do this, or CABLE Output.

## Not tried

- a full hour of playing, and more than two turns through SoundStudio on a calm computer
- signing in after waking with a locked screen
- SoundStudio started after a removal that waits for its restart
- other versions of Windows, a real computer, sleep states other than S1, Microsoft's HLK tests
