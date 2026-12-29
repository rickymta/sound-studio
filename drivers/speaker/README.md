# SoundStudio Virtual Speaker, the driver

Shows one speaker in Windows 11 (x64), **SoundStudio (Virtual Speaker)**, that throws away what is played into it, and no
microphone. SoundStudio records it with the loopback of Windows.
Not signed by Microsoft yet, so it runs in test machines only and is not part of a release.
**Do not install it on a computer you use.**

- `src/driver.cpp`: the driver, on PortCls and WaveRT; parts are from Microsoft's Simple Audio Sample (`LICENSE`)
- `soundstudio-speaker.inx`: the name, the mark by which SoundStudio knows its speaker, and exclusive control turned off
- `tests/probe.cpp`: plays, records and measures in the test machine

The frame of it and the tools are those of the microphone driver of DeckStudio (`drivers/microphone` in the repository deck-studio).

## Build

Needs the C++ tools of Visual Studio. The driver kit comes from NuGet and is not installed. A kit that was downloaded for
DeckStudio is the same one: give its folder with `-Wdk` instead of downloading it again.

```powershell
drivers\speaker\get-wdk.ps1            # once
drivers\speaker\build.ps1              # out\package, not signed
drivers\speaker\build.ps1 -Analyze     # with static analysis for drivers
drivers\speaker\build.ps1 -Probe       # out\probe.exe
```

`-Out` puts the results somewhere else. InfVerif checks the INF in every build.

## Test machine

It is a linked clone of the snapshot `clean` of the machine that `drivers/microphone/vm/new-vm.ps1` of deck-studio makes, and
`vm/in-vm.ps1` there runs things in it. The machine already trusts the certificate `test.pfx`.

```powershell
$vmx = 'D:\DeckStudio-VM\soundstudio-speaker\soundstudio-speaker.vmx'
vmrun -T ws clone D:\DeckStudio-VM\dsmic-test\dsmic-test.vmx $vmx linked -snapshot=clean -cloneName=soundstudio-speaker
drivers\speaker\build.ps1 -Pfx D:\DeckStudio-VM\test.pfx -PfxPassword (gc D:\DeckStudio-VM\password.txt)
in-vm.ps1 -Machine soundstudio-speaker -Files <the three files of out\package, probe.exe, devcon.exe of the kit> -Run '...'
```

In the machine, `verifier /standard /driver soundstudio-speaker.sys` and a restart turn Driver Verifier on; the snapshot
`verifier` of the clone has that. `devcon install soundstudio-speaker.inf ROOT\SoundStudioSpeaker` installs the driver.

## What was measured

2026-12-29, Windows 11 22H2 (22621), 4 processors, 4 GB, VMware Workstation, beside another running machine. Driver Verifier was
on with its standard checks.

| What | Result |
|---|---|
| `build.ps1 -Analyze`, InfVerif | no warning, `INF is VALID` |
| `probe list` | one speaker, "SoundStudio (Virtual Speaker)", with `OWN_SPEAKER`; no microphone |
| `probe loopback 60`, volume 100 % | 0 breaks, level 0.5000, clicks 20.2 ms in the middle, 18.1 to 30.6 ms |
| `probe loopback 20 50` (-10.5 dB) | 0 breaks, level 0.5000, clicks 20.1 ms in the middle, 18.6 to 32.4 ms |
| `probe loopback 20 100 mute` | 0 breaks, level 0.5000, clicks 19.8 ms in the middle, 18.3 to 31.1 ms |
| `probe buffers`, 16 bits and 24 in 32 | from 1 byte to 4 GB asked for, 4,096 to 196,608 bytes given; 0 bytes and unknown formats refused |
| `probe controls` | 2 channels, -96 to 0 dB in steps of 0.5 dB; Windows hears of a change of volume and of mute |
| `probe exclusive` | refused with `AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED` |
| `probe cycle 50` | no crash |
| Removed and installed again | the driver was unloaded without a leak that Verifier reports; the speaker works again |

A delay is the time from when the player hands a click to Windows, with at most two periods (20 ms) waiting, to when the
recorder gets it. It was not yet compared with VB-CABLE, which is not in the test machine.

## Known

- Windows calls every endpoint whose pin is a speaker "Speakers", whatever name the pin has. Only the name that the INF writes
  under `EP\0` gives "SoundStudio"; the first try without it failed for that.
- The two values that turn exclusive control off are those that the settings of Windows write. Microsoft does not document
  them, and the user can turn exclusive control on again. Then the loopback misses programs that use it.

## Not tried

An hour of playing, sleep, removal while something plays, 200 times opened or installed, several programs at once, SoundStudio itself,
other versions of Windows, a real computer, Microsoft's HLK tests.
