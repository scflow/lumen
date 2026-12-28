# Read-only CIM inventory. Each optional class can fail independently.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$groups = @{}
$drivers = @{}
try {
    foreach ($d in Get-CimInstance Win32_PnPSignedDriver -Property DeviceID, DriverVersion, DriverProviderName) {
        if ($d.DeviceID) { $drivers[$d.DeviceID] = $d }
    }
} catch {}

function Get-LumenInventoryGroup([string]$kind, [string]$className) {
    $items = @()
    foreach ($dev in Get-CimInstance -ClassName $className) {
        if (!$dev.PNPDeviceID -or ($kind -eq 'network' -and !$dev.PhysicalAdapter)) { continue }
        $driver = $drivers[$dev.PNPDeviceID]
        $values = @{
            driver = $driver.DriverProviderName
            version = $driver.DriverVersion
            firmware = $dev.FirmwareRevision
            serial = $dev.SerialNumber
            mac = $dev.MACAddress
        }
        if ($kind -eq 'gpu') {
            $values.vendor = $dev.AdapterCompatibility
            if (!$values.version) { $values.version = $dev.DriverVersion }
        }
        if ($kind -eq 'network') {
            if ($dev.NetConnectionStatus -eq 2) {
                $values.state = 'up'
                if ($dev.Speed -gt 0 -and $dev.AdapterTypeID -ne 9 -and $dev.Name -notmatch 'Wi-Fi|Wireless|802\.11|WLAN') {
                    $values.speed_mbps = [math]::Round($dev.Speed / 1000000)
                }
            } elseif ($dev.NetConnectionStatus -eq 7) {
                $values.state = 'down'
            }
        } elseif ($dev.Status -in 'OK','Error','Degraded') {
            $values.state = $dev.Status.ToLowerInvariant()
        }
        $data = @{}
        foreach ($pair in $values.GetEnumerator()) {
            $value = ([string]$pair.Value).Trim()
            if ($value) { $data[$pair.Key] = $value }
        }
        $name = if ($kind -eq 'disk' -and $dev.Model) { $dev.Model } else { $dev.Name }
        $items += @{id = [string]$dev.PNPDeviceID; name = [string]$name; fields = $data}
    }
    $groups[$kind] = $items
}

foreach ($entry in @{gpu='Win32_VideoController'; disk='Win32_DiskDrive'; network='Win32_NetworkAdapter'; controller='Win32_SCSIController'}.GetEnumerator()) {
    try { Get-LumenInventoryGroup $entry.Key $entry.Value } catch {}
}
@{groups = $groups} | ConvertTo-Json -Compress -Depth 6
