$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$WarningPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
if ([Environment]::OSVersion.Platform -ne 'Win32NT') { exit 69 }

function Read-Rows([scriptblock] $read) {
    try {
        @{ status = 'ok'; rows = @(& $read) }
    } catch {
        $status = switch ($_.CategoryInfo.Category) {
            'PermissionDenied' { 'denied' }
            'SecurityError' { 'denied' }
            'NotImplemented' { 'unsupported' }
            default { 'error' }
        }
        if ($_.Exception -is [UnauthorizedAccessException] -or [string] $_.Exception.StatusCode -eq 'AccessDenied') {
            $status = 'denied'
        } elseif ($_.Exception -is [System.Management.Automation.CommandNotFoundException]) {
            $status = 'unsupported'
        } elseif ($_.FullyQualifiedErrorId -like 'CmdletizationQuery_NotFound_*') {
            $status = 'ok'
        }
        @{ status = $status; rows = @() }
    }
}

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$data = @{
    hostname = [Environment]::MachineName
    user = $identity.Name
    ip_interfaces = Read-Rows {
        Get-NetIPInterface -PolicyStore ActiveStore | Select-Object InterfaceIndex, InterfaceAlias,
            @{n='family';e={[int] $_.AddressFamily}}, @{n='state';e={[string] $_.ConnectionState}}, InterfaceMetric
    }
    addresses = Read-Rows {
        Get-NetIPAddress -PolicyStore ActiveStore | Select-Object InterfaceIndex, InterfaceAlias,
            @{n='family';e={[int] $_.AddressFamily}}, IPAddress, PrefixLength
    }
    adapters = Read-Rows {
        Get-NetAdapter -IncludeHidden | Select-Object InterfaceIndex, @{n='state';e={[string] $_.Status}}
    }
    visible_adapters = Read-Rows { Get-NetAdapter | Select-Object InterfaceIndex }
}
foreach ($family in @('IPv4', 'IPv6')) {
    $data[$family.ToLowerInvariant()] = Read-Rows {
        Get-NetRoute -AddressFamily $family -PolicyStore ActiveStore |
            Select-Object InterfaceIndex, InterfaceAlias, DestinationPrefix, NextHop, RouteMetric
    }
}
[Console]::WriteLine('NETWARD/WINDOWS/1')
[Console]::WriteLine((ConvertTo-Json -InputObject $data -Depth 6 -Compress))
