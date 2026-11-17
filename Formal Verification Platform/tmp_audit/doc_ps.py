import io, re

P = 'DEV/LANGUAGE_AUDIT_HANDOFF.md'
with io.open(P, encoding='utf-8', newline='') as f:
    b = f.read()
crlf = '\r\n' in b
s = b.replace('\r\n', '\n')

PS_NEW = '''- **`powershell` (`608/708 = 85.88%`, `100` Findings — 2159 Dateien, 2447 Funktionen, `dbatools`/`pester`/`posh-git`/`scoop`, zwei Läufe key-identisch über 100 Keys):**
  - **Baseline vor diesem Block: `630/820 = 76.83%` · `190` Findings** (`ps-unchecked-error` 188, `ps-command-injection` 2; alle als `proved` markiert, weil dieses Frontend Findings ohne Beweiser führt). 59 Dateien mit Findings, Spitze `Pester.SessionState.Mock.ps1` (23), `decompress.ps1` (9), `download.ps1` (8), `FleetCore.psm1` (6). Endstand: **608/708 · 100** (`ps-unchecked-error` 98, `ps-command-injection` 2).
  - **Ursache 1 — Text, der kein Code ist (messbar, `−86` Obligations / `−78` Findings):** die Analyse las `<# … #>`-Hilfeblöcke und Here-String-Rümpfe als Programm. Beleg: `pester/src/functions/Pester.SessionState.Mock.ps1:143/667/669/676/751/753/760/786/797` — lauter Beispielzeilen aus der `.SYNOPSIS` (`Mock Set-Content {}`, „This will throw an exception if some code calls Set-Content"), gemeldet als ungeschützte Cmdlet-Aufrufe; ebenso `Get-DbaReportingService.ps1:56` und `Add-DbaDbRoleMember.ps1:75` (`PS C:\\> $servers = Get-Content …`) und `New-DbaAzAccessToken.ps1:140`/`download.ps1:617` (Here-String). Neu: `strip_non_code` blendet Blockkommentare, Here-String-Rümpfe und `#`-Kommentare außerhalb von Quotes aus (Zeilennummern bleiben stabil), `extract_functions` sieht dieselbe Sicht. Wirkung: 2527 → 2447 Funktionen, 630/820 → 622/734 · 112. Test `test_ps_documentation_is_not_a_cmdlet_call`; Gegenprobe: der echte `Remove-Item $p` derselben Funktion bleibt Finding.
  - **Ursache 2 — nur die Kommandoposition ruft ein Cmdlet auf (messbar, `−26` Obligations / `−25` Beweise):** `lower.contains(cmdlet)` traf jede Nennung, also auch `Mock Set-Content {}`, `Should -Invoke Set-Content`, `function Invoke-RestMethod {` und `Write-Host '… Get-Content …'`. Beleg: `janitor-runbook.Tests.ps1:22` (`function Invoke-RestMethod {` als Pester-Mock), `Export-DbaInstance.Tests.ps1:289/301` (`function Copy-Item`/`function Remove-Item`), `Mock.Global.Tests.ps1:24/25`. Neu: `command_position_tokens` liefert die Kommandos eines Statements (Statement-Start, nach `|` `;` `{` `}` `(` `&`, rechte Seite einer Zuweisung, quotes- und kommentarbewusst); nur sie erzeugen eine Obligation. 622/734 → 597/708 · 111. Test `test_ps_cmdlet_in_argument_position_is_not_a_call`; Gegenprobe: `Remove-Item $p` bleibt Finding.
  - **Ursache 3 — `-ErrorAction` jeder Schreibweise und `-not` als Negation (messbar, `+4` Beweise, `−4` Findings):** `-EA Stop` (Alias) und `-EA:Stop` wurden nicht als Fehlerbehandlung erkannt, `-not (Test-Path $p)` nicht als Guard (nur `!(Test-Path …)`). Beleg: 13 `-ea stop`-Stellen im Korpus, `Get-DbaBuild.ps1:228`/`Find-DbaCommand.ps1:148` (`-not (Test-Path …)`). Neu: `error_action_parameter` akzeptiert `-ErrorAction`/`-EA` in jeder Form (auch `SilentlyContinue`/`Ignore` — eine Entscheidung über Fehler, deshalb bewusst nicht auf `Stop` verengt: das erzeugte bei 31 Stellen Fehlalarme), `apply_ps_guard` behandelt `-not` wie `!`. 597/708 → 601/708 · 107. Tests `test_ps_error_action_alias_counts_as_handling`, `test_ps_not_is_the_same_negation_as_bang`; Gegenproben: `Remove-Item $p` ohne `-EA` und `-not (Test-Path)` **ohne** terminierenden Zweig bleiben Findings.
  - **Ursache 4 — Dateiherkunft aus `Get-ChildItem`-Schleifen (messbar, `+7` Beweise, `−7` Findings):** `$files = Get-ChildItem …; foreach ($file in $files) { Remove-Item -Path $file.FullName }` — jedes Element einer `Get-ChildItem`-Kollektion existiert, also kann das `Remove-Item` nicht am fehlenden Pfad scheitern. Beleg: `scoop/lib/logfilescript.ps1:19/39/64`, `dbatools/…/Install-DbaParquet.ps1:403`. Neu: `PsEnv.path_collections` (Zuweisung aus `Get-ChildItem`, gelöscht bei jeder Neuzuweisung) und `foreach_header` binden die Schleifenvariable in `existing`. 601/708 → 608/708 · 100. Test `test_ps_childitem_loop_binds_existing_paths`; Gegenproben: Schleife über einen Parameter und Neuzuweisung der Kollektion lassen das Finding stehen.
  - **Ursache 5 — geschriebener Pfad existiert danach (sound, im Korpus wirkungslos):** ein selbst geschütztes `Set-Content`/`New-Item`/`Copy-Item -Destination $p` kann nicht still scheitern, also existiert `$p` für den Rest der Funktion; `Remove-Item $p` vergisst die Tatsache. Test `test_ps_created_path_is_proved_for_later_reads` (mit zwei Gegenproben). **Korpuswirkung 0**, weil die verbleibenden Stellen ihre Ziele als Klammerausdruck (`(Join-Path …)`, `(Join-DbaPath …)`) bilden — bewusst nicht geraten.
  - **Bilanz und Entscheidung:** Beweise 630 → 608 **absolut**, Trefferquote 76,83 % → **85,88 %**, Findings 190 → 100. Die absoluten Beweise sinken, weil 112 Obligations verschwanden, die überhaupt keine Aufrufe waren (Kommentar-, Here-String- und Argumenttext); 33 davon waren vorher als „bewiesen" gezählt — also falsche Beweise über Nicht-Code. Auf der gemeinsamen Obligationsmenge (708) bringen Ursache 3 und 4 zusammen **+11 Beweise**. Der Soundness-Fix bleibt drin (Kommentar ist kein Programm), die Zahl steht hier statt weggeregelt zu werden.
  - **Restprofil (`100`, ehrlich):** 98 `ps-unchecked-error` in 59 Dateien — echte Aufrufe ohne `try/catch`, ohne `-ErrorAction`, ohne `$ErrorActionPreference = 'Stop'` in der Datei. Spitzen: `scoop/lib/decompress.ps1` 9 (`Remove-Item $DestinationPath -Recurse -Force` nach einem `Test-Path` auf einen **Unterpfad**), `FleetCore.psm1` 6 (`Invoke-RestMethod @splatToken`), `Install-DbaParquet.ps1` 4, `Invoke-DbatoolsRenameHelper.ps1` 4, `download.ps1` 4, dazu Pester-Tests, die `Set-Content` in `BeforeAll` ohne Absicherung aufrufen. 2 `ps-command-injection` (`Invoke-Expression`). Alle 100 sind nach der Klassendefinition echte Treffer.
  - **Offene Punkte mit Zahlen:** (a) **Wrapper-Vertrag** — `FleetCore.psm1:238` ruft `Invoke-RestMethod` in `Invoke-WithRetry -Action { … }`; der Fehler wird im Wrapper gefangen, das ist prozedurübergreifend und im zeilenbasierten Frontend nicht sichtbar (3 Findings in Scriptblock-Argumenten). (b) **Klammerpfade** — `Get-Content (Join-DbaPath $localCachedCopy …)` (`Invoke-DbaDbAzSqlTip.ps1:176/178`) und `Set-Content -Path (Join-Path $root …)` (`bootstrap-runner.Tests.ps1:42/45`): Existenz-Fakten verfolgen nur nackte Variablen (8 Findings). (c) **`Test-Path` auf einen Unterpfad** beweist nichts über das übergeordnete Verzeichnis (`decompress.ps1:211`). (d) `$PSDefaultParameterValues['*:ErrorAction']` ist im Korpus nicht gesetzt; `-EA`-Alias und `-not` waren korpusarm (13 bzw. 18 Stellen), deshalb kleine Effekte.
  - **Warum das Plateau hier liegt:** 85,88 % — der Rest sind echte Vertragsverletzungen. Mehr Beweise bräuchten Interprozedur-Wissen (Wrapper-Contracts, Caller-Guards) und Pfad-Arithmetik (`Join-Path`-Eltern), die dieses AST-Frontend bewusst nicht führt; alles Übrige verschwände nur durch Nichtprüfen.
'''

start = '- **`powershell` (`16/21 = 76.19%`, `5` Findings — unverändert'
i = s.index(start)
j = s.index('\n', i) + 1
s = s[:i] + PS_NEW + s[j:]

old_row = '| 10 | `powershell` | `630/820 = 76.83%` | `190` | 3 |'
new_row = '| 10 | `powershell` | `608/708 = 85.88%` | `100` | 3 |'
assert s.count(old_row) == 1
s = s.replace(old_row, new_row)

old_small = '- **`powershell` (`16/21 = 76.19%`, `5` Findings):** erledigt — alle fünf sind echte ungeschützte Cmdlets, einzeln begründet in §3 (kein `$ErrorActionPreference`, kein `try/catch`, kein `-ErrorAction`).'
new_small = '- **`powershell` (`608/708 = 85.88%`, `100` Findings):** der Korpusblock ist in §3 vollständig belegt (Baseline `630/820` · `190`, fünf Ursachen mit Vorher-Nachher-Zählern, Restprofil, offene Punkte). Die fünf Fälle der kleinen Smoke-Menge (`16/21`) sind unverändert echte ungeschützte Cmdlets.'
assert s.count(old_small) == 1
s = s.replace(old_small, new_small)

if crlf:
    s = s.replace('\n', '\r\n')
with io.open(P, 'w', encoding='utf-8', newline='') as f:
    f.write(s)
print('handoff powershell updated')
