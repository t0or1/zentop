Target amd64-unicode
!include "FileFunc.nsh"
Name "ZENTOP Portable"
OutFile "ZENTOP-Portable-x64.exe"
Icon "zentop.ico"
RequestExecutionLevel user
SilentInstall silent
AutoCloseWindow true
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "ZENTOP"
VIAddVersionKey "FileDescription" "ZENTOP Portable x64"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "ZENTOP contributors"

Section
    ; Each invocation owns its temporary directory. NSIS removes it on exit.
    InitPluginsDir
    SetOutPath "$PLUGINSDIR\ZENTOP"
    File /r "ZENTOP\*.*"
    IfErrors failed
    System::Call 'kernel32::SetEnvironmentVariableW(w "XDG_CONFIG_HOME", w "$EXEDIR\ZENTOP-data")'
    System::Call 'kernel32::SetEnvironmentVariableW(w "XDG_CACHE_HOME", w "$EXEDIR\ZENTOP-data\cache")'
    ${GetParameters} $0
    ClearErrors
    ExecWait '"$OUTDIR\zentop.exe" $0' $1
    IfErrors failed
    SetOutPath "$EXEDIR"
    SetErrorLevel $1
    Quit
failed:
    SetOutPath "$EXEDIR"
    MessageBox MB_ICONSTOP "Could not start ZENTOP. Check the free space and permissions in your temporary folder."
    SetErrorLevel 1
SectionEnd
