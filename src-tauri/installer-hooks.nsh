; Codes of sound-guard --has-cable: 0 VB-CABLE is there, 1 nothing can take in the music.
!macro NSIS_HOOK_POSTINSTALL
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
  ${AndIf} ${FileExists} "$INSTDIR\vb-cable\VBCABLE_Setup_x64.exe"
    nsExec::Exec '"$INSTDIR\sound-guard.exe" --has-cable'
    Pop $0
    ${If} $0 == "1"
      ; VB-Audio asks for the name, the origin and "donationware" to be shown.
      MessageBox MB_YESNO|MB_ICONQUESTION "SoundStudio cần VB-CABLE để nhận tiếng của các app khác, và máy này chưa có.$\r$\n$\r$\nVB-CABLE là phần mềm riêng của VB-Audio (www.vb-cable.com), được kèm nguyên gốc. VB-CABLE là donationware: dùng miễn phí, mọi ủng hộ cho tác giả đều được hoan nghênh (VB-CABLE is a donationware, all participations are welcome).$\r$\n$\r$\nSau khi cài, hai đầu của VB-CABLE mang tên SoundStudio trong danh sách của Windows.$\r$\n$\r$\nCài VB-CABLE bây giờ? Windows sẽ hỏi quyền quản trị, và cài xong cần khởi động lại máy." IDNO cable_declined
      DetailPrint "VB-CABLE (VB-Audio, www.vb-cable.com)"
      ExecShellWait "runas" "$INSTDIR\vb-cable\VBCABLE_Setup_x64.exe" "-i -h"
      nsExec::Exec '"$INSTDIR\sound-guard.exe" --has-cable'
      Pop $0
      ${If} $0 == "0"
        ; The last page then offers the restart.
        SetRebootFlag true
        Goto cable_done
      ${EndIf}
      cable_declined:
      MessageBox MB_OK|MB_ICONINFORMATION "VB-CABLE chưa được cài, nhưng SoundStudio vẫn được cài bình thường.$\r$\n$\r$\nKhi cần, mở SoundStudio và bấm Cài VB-CABLE. Không phải tải thêm gì."
      cable_done:
    ${EndIf}
  ${EndIf}
!macroend

; The cable stays on the computer, so it must not keep the names of an app that is gone.
!macro NSIS_HOOK_PREUNINSTALL
  ; A running app would give them again.
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  nsExec::Exec '"$INSTDIR\sound-guard.exe" --unname-cable'
  Pop $0
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
  ${AndIf} $UpdateMode <> 1
    nsExec::Exec '"$INSTDIR\sound-guard.exe" --has-cable'
    Pop $0
    ${If} $0 == "0"
      MessageBox MB_OK|MB_ICONINFORMATION "VB-CABLE vẫn được giữ lại trên máy, vì chương trình khác có thể đang dùng.$\r$\n$\r$\nNếu không cần nữa, bạn có thể gỡ VB-CABLE trong Cài đặt Windows → Ứng dụng."
    ${EndIf}
  ${EndIf}
!macroend
