# UI -> Tauri contract (branch refs/heads/claude/ui-dfffcb, src/lib/types.ts is the source)

Command arguments (JS side names): set_param{key,value} select_mic{id} select_output{id}
set_always_shared{on} test_output{id} apply_preset{id} save_preset{name} rename_preset{id,name}
delete_preset{id} open_link{target}; no arguments: get_state start stop enable_voice
reclaim_default record_start record_stop. Events: "state", "meters".

Fixed or added relative to the plan
- Failure: every command rejects with a plain Vietnamese sentence as a JSON string (Err(String)).
  Anything else is shown as a generic sentence.
- After every command except set_param the UI calls get_state, so state must be current when the command returns.
- set_param returns the stored value and need not emit "state".
- Device {id,name,direction:"capture"|"render",kind:"normal"|"cableInput"|"cableOutput"|"fxSound"|"bluetooth",
  isDefault,sharedMinMs,exclusiveMinMs}. Send all devices; the UI filters forbidden ones.
- Preset {id,name,builtin,params:{key:value}}: every voice key except voiceGain, with gateOn/compOn = 1.
- save_preset makes the new preset current (presetId). presetId is unchanged by set_param, null after that preset is deleted.
- recording: {startedAt: unix ms | null, last: {folder,seconds,dropped} | null}; record_stop returns the same record as `last`.
- Meters {mic,voice,music,master}: linear peak 0..1 since the previous event.
- micId/outputId/latencyMs may be null. micId/outputId may name an unplugged device.
- micLost must stay until enable_voice succeeds or sound stops; outputLost until next start/select_output.
- open_link("recordings") opens the last take's folder, else the parent folder.
- "Bật tiếng" is disabled when cableInstalled is false.

Dev server: port 1430, strictPort. tauri.conf.json: devUrl http://localhost:1430, frontendDist ../dist.
