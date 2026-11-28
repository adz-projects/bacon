; Process handling around install/uninstall — the same pattern as Kitty's
; installer (Kitty/src-tauri/nsis-hooks.nsh).
;
; Without it, installing or uninstalling while Bacon or the BigTiny engine is
; running fails part-way with "Error opening file for writing" on files that
; are in use: bacon.exe itself, the LiteRT DLLs the engine loads, and the
; kitty-tools / kitty-web servers the engine runs from Bacon's folder. The
; names below are the current ones from `tauri.conf.json`'s `externalBin`.
;
; `nsExec::Exec` (built into NSIS) runs each command hidden, so no console
; window flashes.

; Bacon's own process. Stopped without asking: it belongs to the app being
; installed or removed, and stopping it is implied by the action the user just
; started. (`kitty-tools` / `kitty-web` are not here: they are the engine's
; children, respawned by its health watcher, so they go with the engine below.)
!macro StopBaconProcesses
  nsExec::Exec 'taskkill /F /IM bacon.exe'
  nsExec::Exec 'taskkill /F /IM bacon-mcp.exe'
!macroend

; The BigTiny engine is asked about rather than killed. It is shared — Kitty or
; another app may be attached to it, and a scheduled task can be running with
; no window open — and Bacon's rule for the running app is "never kill it"
; (AGENTS.md). It still has to stop for the install to succeed, so declining
; aborts with a plain explanation instead of the file-in-use errors.
;
; SUFFIX makes the labels unique: this macro is expanded twice (install and
; uninstall) and NSIS would otherwise see duplicate label definitions.
!macro AskToStopDaemon SUFFIX
  ; `find` exits 0 only when the image is in the task list: a presence check
  ; without a plugin.
  nsExec::Exec 'cmd /c tasklist /FI "IMAGENAME eq bigtiny2-daemon.exe" /NH | find /I "bigtiny2-daemon.exe"'
  ; `$R9`, not `$0`: the hook is spliced into Tauri's own installer script,
  ; which uses the low registers around it.
  Pop $R9
  StrCmp $R9 "0" 0 daemon_absent_${SUFFIX}

    ; A silent install (/S) has nobody to ask and must not hang on a dialog.
    IfSilent stop_daemon_${SUFFIX}

    MessageBox MB_YESNO|MB_ICONQUESTION \
      "The BigTiny engine is still running.$\n$\n\
It has to stop before the files it has open can be replaced, but it is shared \
— Kitty or another app may be attached to it, and a scheduled task may be \
running with no window open.$\n$\n\
Stop the engine and continue?" \
      IDYES stop_daemon_${SUFFIX}

    Abort "Cancelled — the BigTiny engine is still running. Re-run this and \
choose Yes to stop it."

  stop_daemon_${SUFFIX}:
    nsExec::Exec 'taskkill /F /IM bigtiny2-daemon.exe'
    ; Its MCP servers are children of the engine and are respawned by its
    ; health watcher, so they go with it rather than before it.
    nsExec::Exec 'taskkill /F /IM kitty-tools.exe'
    nsExec::Exec 'taskkill /F /IM kitty-web.exe'
    nsExec::Exec 'taskkill /F /IM kitty-wasm.exe'

  daemon_absent_${SUFFIX}:
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro StopBaconProcesses
  !insertmacro AskToStopDaemon "install"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro StopBaconProcesses
  !insertmacro AskToStopDaemon "uninstall"
!macroend
