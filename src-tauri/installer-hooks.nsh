; The cable stays on the computer, so it must not keep the name of an app that is gone.
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec '"$INSTDIR\sound-guard.exe" --unname-cable'
  Pop $0
!macroend
