[CmdletBinding()]
param(
    [string] $Workbench = (Join-Path $PSScriptRoot '..\..\..\svoxel\examples\workbench'),
    [string] $Exe = (Join-Path $PSScriptRoot '..\..\target\release\mai.exe'),
    [string] $OutDir = (Join-Path $PSScriptRoot ("..\..\jobs\house-" + (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))),
    [uint64] $Seed = 66
)

$ErrorActionPreference = 'Stop'
$Exe = (Get-Item -LiteralPath $Exe).FullName
$building = (Get-Item -LiteralPath (Join-Path $Workbench 'building.schem')).FullName
$regions = (Get-Item -LiteralPath (Join-Path $Workbench 'building.regions.json')).FullName
if (Test-Path -LiteralPath $OutDir) { throw "Please choose a new output directory. $OutDir already exists." }
$OutDir = (New-Item -ItemType Directory -Path $OutDir).FullName
$job = Join-Path $OutDir 'job'
$manual = Join-Path $OutDir 'manual.plan.json'
$layout = Join-Path $OutDir 'layout.json'
$brief = Join-Path $PSScriptRoot 'house20.json'
$utf8 = [System.Text.UTF8Encoding]::new($false)

function Invoke-MaiExampleStep {
    param([string] $Log, [string[]] $Arguments)
    $lines = & $Exe @Arguments
    $exit = $LASTEXITCODE
    $content = $lines -join [Environment]::NewLine
    if ($Log -and $content) {
        [System.IO.File]::WriteAllText((Join-Path $OutDir $Log), $content + [Environment]::NewLine, $utf8)
    }
    if ($exit -ne 0) { throw "MAI exited with code $exit ($($Arguments[0])). $content" }
    return ($content | ConvertFrom-Json)
}

$oldEncoding = [Console]::OutputEncoding
try {
    [Console]::OutputEncoding = $utf8
    $pair = Invoke-MaiExampleStep -Log 'pair.json' -Arguments @(
        'pair', '--job', $job, '--building', $building, '--regions', $regions
    )
    if (-not $pair.can_plan) { throw 'This input is not ready for planning.' }
    $activation = Invoke-MaiExampleStep -Log 'equilibrium.json' -Arguments @(
        'activate', '--input', (Join-Path $PSScriptRoot '..\demand.json')
    )
    if ($activation.states.Count -ne 4) { throw 'Unexpected number of rule states.' }
    $small = Join-Path $PSScriptRoot 'coupled.json'
    $sample = Join-Path $OutDir 'coupled.plan.json'
    $exact = Invoke-MaiExampleStep -Log 'coupled.json' -Arguments @(
        'solve', '--job', $job, '--brief', $small, '--seed', "$Seed", '--with-matrices', '--out', $sample
    )
    $replay = Invoke-MaiExampleStep -Log 'coupled-audit.json' -Arguments @(
        'check', '--job', $job, '--brief', $small, '--plan', $sample
    )
    if ($replay.status -ne 'FEASIBLE' -or $exact.trace.posterior.support -ne 1204 -or
        $exact.trace.distribution -ne 'EXACT' -or $exact.matrices.spatial.stats.marginal_tv -gt 1e-9) {
        throw 'Coupled table and chair example did not converge or failed independent replay.'
    }
    $null = Invoke-MaiExampleStep -Arguments @(
        'snapshot', '--job', $job, '--out', (Join-Path $OutDir 'snapshot.json')
    )
    $null = Invoke-MaiExampleStep -Arguments @(
        'catalog', '--model', 'sofa', '--out', (Join-Path $OutDir 'sofa.json')
    )
    $hand = Invoke-MaiExampleStep -Log 'manual-audit.json' -Arguments @(
        'audit', '--job', $job, '--brief', (Join-Path $PSScriptRoot 'brief.json'),
        '--placements', (Join-Path $PSScriptRoot 'manual.json'), '--out', $manual
    )
    if ($hand.report.instances -ne 6) { throw 'The manual six-piece plan failed.' }
    $solved = Invoke-MaiExampleStep -Log 'solve.json' -Arguments @(
        'solve', '--job', $job, '--brief', $brief, '--seed', "$Seed", '--out', $layout
    )
    $check = Invoke-MaiExampleStep -Log 'audit.json' -Arguments @(
        'check', '--job', $job, '--brief', $brief, '--plan', $layout
    )
    $path = $check.report.paths[0]
    if ($check.status -ne 'FEASIBLE' -or $check.report.instances -ne 20 -or
        $check.report.seat_markers -ne 7 -or $path.targets.Count -ne 2 -or $path.isolated -ne 0 -or
        $check.plan.base_hash -ne $pair.base_hash -or $solved.trace.brief_hash -ne $check.plan.brief_hash -or
        ($check.report | ConvertTo-Json -Compress -Depth 20) -cne ($solved.report | ConvertTo-Json -Compress -Depth 20)) {
        throw 'Independent audit disagrees with the solved example.'
    }
    [pscustomobject]@{
        Status = $check.status
        JointLayouts = $exact.trace.posterior.support
        RuleState = $exact.trace.condition.state
        ChairProbability = $exact.trace.posterior.presence.guest
        WalkRounds = $solved.trace.walk.rounds
        MatrixReport = Join-Path $OutDir 'coupled.json'
        Instances = $check.report.instances
        SeatMarkers = $check.report.seat_markers
        Isolated = $path.isolated
        Layout = $layout
        Audit = Join-Path $OutDir 'audit.json'
    }
}
finally {
    [Console]::OutputEncoding = $oldEncoding
}
