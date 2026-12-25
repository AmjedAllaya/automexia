# Dot-sourced only by the isolated native-window harness.
function Test-AutomexiaSharedColorPicker {
    function Wait-Color($Predicate) {
        $deadline = [DateTime]::UtcNow.AddSeconds(15)
        do {
            $state = Read-AutomexiaSnapshot
            if (& $Predicate $state) { return $state }
            Start-Sleep -Milliseconds 25
        } while ([DateTime]::UtcNow -lt $deadline)
        Write-Host ("State: open={0}, ready={1}, category={2}, controls={3}, editor={4}, draft={5}, search={6}, tab-menu={7}" -f $state.settings.open, $state.settings.ready, $state.settings.active_category, (($state.settings.controls | ForEach-Object id) -join ','), $state.settings.color_editor.id, ($state.settings.color_editor.draft_color -join ','), $state.settings.search_bytes, $state.tab_appearance_open)
        throw "Shared color picker did not settle: $script:testStage"
    }
    function Color-Key([int]$Key) {
        if (-not [AutomexiaResizeDriver]::SendModifiedKeyTap($window, $Key, $false, $false, $false)) { throw 'Color key lost focus' }
    }
    function Color-Focus([string]$Focus) {
        $null = Wait-Color { param($s) $s.settings.ready -and $s.settings.color_editor.palette.focus -eq $Focus }
    }
    function Color-Focus-Like([string]$Pattern) {
        $null = Wait-Color { param($s) $s.settings.ready -and $s.settings.color_editor.palette.focus -like $Pattern }
    }
    function Color-Click($Bounds, $Scale) {
        $x = [int][Math]::Round(($Bounds[0] + $Bounds[2] * 0.5) * $Scale)
        $y = [int][Math]::Round(($Bounds[1] + $Bounds[3] * 0.5) * $Scale)
        if (-not [AutomexiaResizeDriver]::ActivateWindow($window) -or
            -not [AutomexiaResizeDriver]::MovePhysicalPointerToClient($window, $x, $y)) { throw 'Color click lost focus' }
        $null = Wait-Color { param($s) $s.settings.ready -and $null -ne $s.settings.pointer -and [Math]::Abs($s.settings.pointer[0] - $x / $Scale) -le 1 -and [Math]::Abs($s.settings.pointer[1] - $y / $Scale) -le 1 }
        if (-not [AutomexiaResizeDriver]::SendPhysicalLeftClick($window, $x, $y)) { throw 'Color pointer lost ownership' }
    }
    function Color-Row([string]$Id) {
        $script:testStage = "row $Id"
        $state = Wait-Color { param($s) $s.settings.ready -and -not $s.settings.save_pending -and @($s.settings.controls | Where-Object id -eq $Id).Count -eq 1 }
        Color-Click (@($state.settings.controls | Where-Object id -eq $Id)[0].bounds) $state.scale_factor
    }
    function Color-Control([string]$Focus) {
        $state = Wait-Color { param($s) $s.settings.ready -and @($s.settings.color_editor.palette.controls | Where-Object focus -eq $Focus).Count -eq 1 }
        Color-Click (@($state.settings.color_editor.palette.controls | Where-Object focus -eq $Focus)[0].bounds) $state.scale_factor
    }
    $script:testStage = 'open shared color editor'
    [void][AutomexiaResizeDriver]::MoveWindow($window, 20, 20, 1250, 820, $true)
    Send-AutomexiaTestControl 'open-terminal-appearance:shared-color-picker'
    Color-Row 'appearance.font_size'
    # Search narrows the real feature catalog and reveals a lower color row.
    $state = Wait-Color { param($s) $s.settings.ready -and $s.settings.active_category -eq 'appearance.font_size' }
    Color-Click $state.settings.search_button $state.scale_factor
    if (-not [AutomexiaResizeDriver]::SendModifiedKeyTap($window,0x41,$false,$true,$false)) { throw 'Color search selection failed' }
    foreach ($key in @(0x46,0x4F,0x52,0x45,0x47,0x52,0x4F,0x55,0x4E,0x44)) { Color-Key $key }
    $null = Wait-Color { param($s) $s.settings.search_bytes -eq 10 }
    Color-Row 'fonts.colors.foreground'
    $state = Wait-Color { param($s) $s.settings.ready -and $s.settings.color_editor.id -eq 'fonts.colors.foreground' }
    function Color-Reopen([string]$Draft) {
        $null = Wait-Color { param($s) $s.settings.ready -and -not $s.settings.save_pending -and $null -eq $s.settings.color_editor }
        Color-Row 'fonts.colors.foreground'
        $state = Wait-Color { param($s) $s.settings.ready -and $s.settings.color_editor.id -eq 'fonts.colors.foreground' -and (-not $Draft -or ($s.settings.color_editor.draft_color -join ',') -eq $Draft) }
        Color-Focus 'Value'
        return $state
    }
    function Color-Count([string]$Row, [int]$Count) {
        $null = Wait-Color { param($s) $s.settings.ready -and -not $s.settings.save_pending -and @($s.settings.color_editor.palette.controls | Where-Object focus -like "Swatch($Row, *").Count -eq $Count }
    }
    $script:testStage = 'Tab visits the field, swatches, buttons and picker'
    Color-Focus 'Value'
    foreach ($focus in @('Copy', 'Swatch(*', 'Save', 'Reset', 'Cancel', 'Apply', 'Area', 'Hue')) {
        Color-Key 0x09
        $state = Wait-Color { param($s) $s.settings.ready -and ($s.settings.color_editor.palette.focus -like $focus -or $s.settings.color_editor.palette.focus -eq 'Pick') }
        if ($state.settings.color_editor.palette.focus -eq 'Pick') {
            # The pick button sits beside Copy or between Reset and Cancel, by window width.
            Color-Key 0x09
            Color-Focus-Like $focus
        }
    }
    Color-Key 0x1B
    $state = Color-Reopen ''
    $script:testStage = 'arrows move through the swatch grid'
    Color-Key 0x28
    $null = Wait-Color { param($s) $s.settings.color_editor.palette.focus -like 'Swatch(*' }
    Color-Key 0x24
    $null = Wait-Color { param($s) $s.settings.color_editor.palette.focus -like 'Swatch(*, 0)' }
    Color-Key 0x25
    $null = Wait-Color { param($s) $s.settings.color_editor.palette.focus -notlike 'Swatch(*, 0)' }
    Color-Key 0x27
    $null = Wait-Color { param($s) $s.settings.color_editor.palette.focus -like 'Swatch(*, 0)' }
    Color-Key 0x1B
    $state = Color-Reopen ''
    $script:testStage = 'theme swatch draft and apply'
    $old = $state.settings.color_editor.draft_color -join ','
    Color-Control 'Swatch(Theme, 1)'
    $state = Wait-Color { param($s) $s.settings.ready -and $null -ne $s.settings.color_editor -and ($s.settings.color_editor.draft_color -join ',') -ne $old }
    Color-Focus 'Apply'
    $chosen = $state.settings.color_editor.draft_color -join ','
    Color-Key 0x58
    Color-Key 0x41
    $state = Color-Reopen $chosen
    $script:testStage = 'swatch draft and cancellation'
    Color-Control 'Swatch(Theme, 4)'
    Color-Focus 'Apply'
    Color-Key 0x58
    Color-Key 0x1B
    $state = Color-Reopen $chosen
    $script:testStage = 'custom color is saved and offered as recent'
    if (-not [AutomexiaResizeDriver]::ReplaceColorHex($window, '#ABCDEF')) { throw 'Color custom input failed' }
    $null = Wait-Color { param($s) $s.settings.ready -and ($s.settings.color_editor.draft_color -join ',') -eq '171,205,239,255' }
    Color-Key 0x72
    Color-Count 'Saved' 1
    Color-Key 0x0D
    $null = Wait-Color { param($s) $s.settings.ready -and -not $s.settings.save_pending -and $null -eq $s.settings.color_editor }
    $preferences = Join-Path $configRoot $preferenceRelativePath
    $stored = Get-Content -LiteralPath $preferences -Raw
    if ($stored -notmatch 'color-favorites\s*=\s*\[\s*\[\s*171,\s*205,\s*239,\s*255') { throw 'Saved color did not persist' }
    if ($stored -notmatch 'recent-colors\s*=\s*\[\s*\[\s*171,\s*205,\s*239,\s*255') { throw 'Applied color did not persist as recent' }
    $state = Color-Reopen '171,205,239,255'
    if (-not [string]::IsNullOrWhiteSpace($ModalCaptureDirectory)) {
        $null = New-Item -ItemType Directory -Force -Path $ModalCaptureDirectory
        $null = [AutomexiaResizeDriver]::CaptureClientFrame($window, (Join-Path $ModalCaptureDirectory 'picker.png'))
    }
    $script:testStage = 'Delete removes the saved color'
    Color-Key 0x28
    Color-Focus 'Swatch(Saved, 0)'
    Color-Key 0x2E
    Color-Count 'Saved' 0
    Color-Control 'Swatch(Recent, 0)'
    Color-Focus 'Apply'
    Color-Key 0x1B
    Color-Key 0x1B
    Color-Key 0x1B
    Color-Key 0x1B
    $null = Wait-Color { param($s) -not $s.settings.open }
    $script:testStage = 'tab appearance delegates to shared picker'
    $state = Read-AutomexiaSnapshot
    $x = [int](140 * $state.scale_factor); $y = [int](24 * $state.scale_factor)
    if (-not [AutomexiaResizeDriver]::ActivateWindow($window) -or -not [AutomexiaResizeDriver]::MovePhysicalPointerToClient($window, $x, $y)) { throw 'Tab appearance pointer failed' }
    $null = Wait-Color { param($s) [Math]::Abs($s.pointer.x - $x) -le 1 -and [Math]::Abs($s.pointer.y - $y) -le 1 }
    if (-not [AutomexiaResizeDriver]::SendPhysicalRightClick($window, $x, $y)) { throw 'Tab appearance click failed' }
    $null = Wait-Color { param($s) $s.tab_appearance_open }
    $script:testStage = 'tab F2 opens shared editor'
    Color-Key 0x71
    $state = Wait-Color { param($s) $s.settings.ready -and $s.settings.color_editor.id -eq 'tab.color' }
    $script:testStage = 'apply tab color'
    if (-not [AutomexiaResizeDriver]::ReplaceColorHex($window, '#789ABC')) { throw 'Tab custom input failed' }
    $null = Wait-Color { param($s) ($s.settings.color_editor.draft_color -join ',') -eq '120,154,188,255' }
    Color-Key 0x0D
    $null = Wait-Color { param($s) -not $s.settings.open }
    $script:testStage = 'reopen saved tab color'
    if (-not [AutomexiaResizeDriver]::MovePhysicalPointerToClient($window, $x, $y)) { throw 'Tab appearance reopen pointer failed' }
    $null = Wait-Color { param($s) [Math]::Abs($s.pointer.x - $x) -le 1 -and [Math]::Abs($s.pointer.y - $y) -le 1 }
    if (-not [AutomexiaResizeDriver]::SendPhysicalRightClick($window, $x, $y)) { throw 'Tab appearance reopen click failed' }
    $null = Wait-Color { param($s) $s.tab_appearance_open }
    Color-Key 0x71
    $state = Wait-Color { param($s) $s.settings.ready -and $s.settings.color_editor.id -eq 'tab.color' -and ($s.settings.color_editor.draft_color -join ',') -eq '120,154,188,255' }
    Color-Key 0x1B
    $null = Wait-Color { param($s) -not $s.settings.open }
    Write-Output 'PASS: Tab order, swatch arrows, F3 save and Delete, draft cancellation, persisted saved and recent colors and tab color delegation'
}
