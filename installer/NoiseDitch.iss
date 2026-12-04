[Setup]
AppId=NoiseDitch
AppName=Noise Ditch
AppVersion={#AppVersion}
AppComments=Uses VB-CABLE by VB-Audio (vb-cable.com). VB-CABLE is donationware.
DefaultDirName={autopf}\Noise Ditch
DisableProgramGroupPage=yes
DisableFinishedPage=no
UninstallDisplayIcon={app}\noise-ditch.exe
OutputDir=..\target\installer
OutputBaseFilename=NoiseDitchSetup
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0.18362
PrivilegesRequired=admin
ArchiveExtraction=full
CloseApplications=yes
RestartApplications=no
SetupLogging=yes

[Files]
Source: "{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#CableZip}"; DestName: "VBCABLE_Driver_Pack46.zip"; Flags: dontcopy
Source: "..\assets\fonts\montserrat\OFL.txt"; DestDir: "{app}\licenses"; DestName: "Montserrat-OFL.txt"; Flags: ignoreversion

[Icons]
Name: "{commonprograms}\Noise Ditch"; Filename: "{app}\noise-ditch.exe"; Parameters: "--dashboard"

[Code]
var
  InstallCable: Boolean;
  RestartForCable: Boolean;
  CableSetupFailed: Boolean;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Status: Integer;
begin
  Result := '';
  try
    ExtractTemporaryFile('noise-ditch.exe');
  except
    Result := 'Setup could not extract the audio device checker. See the setup log.';
    Log(GetExceptionMessage);
    exit;
  end;
  if not Exec(ExpandConstant('{tmp}\noise-ditch.exe'), '--check-vb-cable',
    ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, Status) then
  begin
    Result := 'Setup could not check Windows audio devices. See the setup log and try again.';
    exit;
  end;

  Log(Format('VB-CABLE endpoint check returned %d', [Status]));
  InstallCable := Status = 1;
  case Status of
    0: ;
    1: begin
      if WizardSilent then
        Result := 'VB-CABLE is missing. Install it and restart Windows before running silent setup.'
      else
      begin
        try
          ExtractTemporaryFile('VBCABLE_Driver_Pack46.zip');
          ExtractArchive(ExpandConstant('{tmp}\VBCABLE_Driver_Pack46.zip'),
            ExpandConstant('{tmp}\vbcable'), '', True, nil);
        except
          Result := 'Setup could not extract VB-CABLE. See the setup log.';
          Log(GetExceptionMessage);
        end;
      end;
    end;
    3: Result := 'Only one VB-CABLE endpoint is active. Enable CABLE Input and CABLE Output in Windows Sound, or repair VB-CABLE and restart Windows. Then run setup again.';
  else
    Result := 'Windows audio devices could not be checked. Check that Windows Audio is running and try again.';
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Status: Integer;
  DriverDir: String;
begin
  if (CurStep <> ssPostInstall) or not InstallCable then
    exit;

  MsgBox('Noise Ditch uses VB-CABLE from VB-Audio (vb-cable.com). VB-CABLE is donationware. Select Install Driver in the next window, then let Noise Ditch Setup finish before restarting Windows.',
    mbInformation, MB_OK);
  DriverDir := ExpandConstant('{tmp}\vbcable');
  if Exec(DriverDir + '\VBCABLE_Setup_x64.exe', '', DriverDir, SW_SHOWNORMAL,
    ewWaitUntilTerminated, Status) then
  begin
    Log(Format('VB-CABLE setup returned %d', [Status]));
    RestartForCable := (Status = 0) or (Status = 3010);
    CableSetupFailed := not RestartForCable;
  end
  else
  begin
    Log(Format('Could not launch VB-CABLE setup: %d', [Status]));
    CableSetupFailed := True;
  end;

  if CableSetupFailed then
    MsgBox('Noise Ditch is installed. VB-CABLE setup did not complete. Run Noise Ditch Setup again to retry the driver installation.',
      mbError, MB_OK);
end;

function NeedRestart: Boolean;
begin
  Result := RestartForCable;
end;

procedure CurPageChanged(CurPageID: Integer);
var
  Instructions: String;
begin
  if CurPageID <> wpFinished then
    exit;

  if CableSetupFailed then
    Instructions := 'Run setup again to install VB-CABLE.'
  else
    Instructions := 'Open Noise Ditch from Start. In your softphone, set the microphone to CABLE Output (or Noise Ditch Microphone) and the speaker to your Jabra headset.';

  if RestartForCable then
    Instructions := 'If you installed the driver, restart first. If you closed driver setup without installing it, run Noise Ditch Setup again.' + #13#10#13#10 + Instructions;
  WizardForm.FinishedLabel.Caption :=
    WizardForm.FinishedLabel.Caption + #13#10#13#10 + Instructions;
end;
