# Только ACE DAO (метаданные) и System.Data.OleDb. Данные поступают через JSON.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$job = Get-Content -Raw -Encoding UTF8 job.json | ConvertFrom-Json
$path = Join-Path (Get-Location).Path $job.file
$db = $null
$con = $null
function Read-Rows($sql, $limit) {
    $cmd = $con.CreateCommand()
    $cmd.CommandTimeout = 6
    $cmd.CommandText = $sql
    $reader = $cmd.ExecuteReader()
    try {
        $rows = [Collections.ArrayList]::new()
        while ($rows.Count -lt $limit -and $reader.Read()) {
            $row = [Collections.ArrayList]::new()
            for ($i=0; $i -lt $reader.FieldCount; $i++) {
                $v = $reader.GetValue($i)
                if ($v -is [DBNull]) { $v=$null }
                elseif ($v -is [byte[]]) { $v='[binary]' }
                elseif ($v -is [datetime]) { $v=$v.ToString('yyyy-MM-dd HH:mm:ss') }
                elseif ($v -is [string] -and $v.Length -gt 4096) { $v=$v.Substring(0,4096) }
                [void]$row.Add($v)
            }
            [void]$rows.Add($row)
        }
        return ,$rows
    } finally { $reader.Close(); $cmd.Dispose() }
}
try {
    $engine = New-Object -ComObject DAO.DBEngine.120
    $db = $engine.OpenDatabase($path,$false,$true)
    $local = @()
    $links = [Collections.ArrayList]::new()
    $queries = @()
    $tables = @()
    foreach ($t in $db.TableDefs) {
        if ($t.Name -match '^(MSys|~)' -or $t.Connect -or ($t.Attributes -band 0x60000000)) {continue}
        $local += $t.Name
        $fields = @(foreach ($f in $t.Fields) {
            $type = @{1='BIT';2='BYTE';3='SHORT';4='LONG';5='CURRENCY';6='SINGLE';7='DOUBLE';8='DATETIME';10='TEXT';11='BINARY';12='MEMO';15='GUID';20='DECIMAL'}[[int]$f.Type]
            if (!$type) {$type=[string]$f.Type}
            @{name=$f.Name;type=$type}
        })
        $tables += @{name=$t.Name;fields=$fields}
    }
    foreach ($q in $db.QueryDefs) {
        if ($q.Name -notmatch '^(MSys|~)') { $queries += @{name=$q.Name;sql=$q.SQL} }
    }
    foreach ($r in $db.Relations) {
        foreach ($f in $r.Fields) {
            [void]$links.Add(@($r.Table,$f.Name,$r.ForeignTable,$f.ForeignName,$r.Attributes))
        }
    }
    $db.Close()
    $db=$null
    if ($job.phase -eq 'meta') {
        @{local=$local;links=$links;queries=$queries} | ConvertTo-Json -Compress -Depth 10
        exit
    }
    $builder=[System.Data.OleDb.OleDbConnectionStringBuilder]::new()
    $builder['Data Source']=$path
    $builder['Mode']='Read'
    foreach ($version in '16.0','12.0') {
        try {
            $builder.Provider="Microsoft.ACE.OLEDB.$version"
            $con=[System.Data.OleDb.OleDbConnection]::new($builder.ConnectionString)
            $con.Open()
            break
        } catch { if ($version -eq '12.0') {throw} }
    }
    foreach ($t in $tables) {
        $name=$t.name.Replace(']',']]')
        $t.rows=Read-Rows "SELECT TOP 100 * FROM [$name]" 100
    }
    try { $links=Read-Rows 'SELECT szReferencedObject,szReferencedColumn,szObject,szColumn,grbit FROM MSysRelationships' 4096 } catch { }
    $results=[Collections.ArrayList]::new()
    foreach ($sql in $job.sql) {
        try { [void]$results.Add((Read-Rows $sql 1001)) }
        catch { [void]$results.Add(@{error=$_.Exception.Message}) }
    }
    @{tables=$tables;links=$links;queries=$queries;results=$results;driver='OLEDB'} | ConvertTo-Json -Compress -Depth 10
} catch {
    @{error=$_.Exception.Message} | ConvertTo-Json -Compress
} finally {
    if ($null -ne $db) {$db.Close()}
    if ($null -ne $con) {$con.Dispose()}
}
