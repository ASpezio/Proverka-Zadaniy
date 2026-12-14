# Только ACE DAO (метаданные) и System.Data.OleDb. Данные поступают через JSON.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$job = Get-Content -Raw -Encoding UTF8 job.json | ConvertFrom-Json
# Join-Path и ConvertFrom-Json могут вернуть обёртку PSObject.
# Передаём DAO и OleDb значения CLR, в том числе для параметров типа Object.
[string]$path = [IO.Path]::Combine([string](Get-Location).Path, [string]$job.file)
$db = $null
$con = $null
# Только имена документов DAO. Не запускаем Access или код из базы.
# Пустой массив означает отсутствие объектов, null — каталог недоступен.
function Read-ObjectNames([string]$kind) {
    try {
        $names = [Collections.ArrayList]::new()
        $documents = $db.Containers.Item([string]$kind).Documents
        if ($null -eq $documents -or $documents.Count -gt 1024) {return $null}
        foreach ($document in $documents) {
            [string]$name = $document.Name
            if ($name -and $name -notmatch '^(MSys|~)') { [void]$names.Add($name) }
        }
        return ,$names
    } catch {return $null}
}
function Read-Rows([string]$sql, [int]$limit) {
    $cmd = $con.CreateCommand()
    $cmd.CommandTimeout = 6
    $cmd.CommandText = [string]$sql
    $reader = $cmd.ExecuteReader()
    try {
        $rows = [Collections.ArrayList]::new()
        while ($rows.Count -lt $limit -and $reader.Read()) {
            $row = [Collections.ArrayList]::new()
            for ($i=0; $i -lt $reader.FieldCount; $i++) {
                $v = $reader.GetValue($i)
                if ($null -eq $v -or $v -is [System.DBNull]) { $v=$null }
                elseif ($v -is [byte[]]) { $v='[BLOB]' }
                elseif ($v -is [datetime]) { $v=$v.ToString('yyyy-MM-dd HH:mm:ss') }
                elseif ($v -is [string] -or $v -is [Guid]) {
                    $v = [string]$v
                    if ($v.Length -gt 4096) { $v=$v.Substring(0,4096) }
                }
                [void]$row.Add($v)
            }
            [void]$rows.Add($row)
        }
        return ,$rows
    } finally { $reader.Close(); $cmd.Dispose() }
}
try {
    $engine = New-Object -ComObject DAO.DBEngine.120
    $db = $engine.OpenDatabase([string]$path,$false,$true)
    $local = @()
    $links = [Collections.ArrayList]::new()
    $queries = @()
    $tables = @()
    foreach ($t in $db.TableDefs) {
        [string]$tableName = $t.Name
        if ($tableName -match '^(MSys|~)' -or $t.Connect -or ($t.Attributes -band 0x60000000)) {continue}
        $local += $tableName
        $fields = @(foreach ($f in $t.Fields) {
            $type = @{1='BIT';2='BYTE';3='SHORT';4='LONG';5='CURRENCY';6='SINGLE';7='DOUBLE';8='DATETIME';10='TEXT';11='BINARY';12='MEMO';15='GUID';20='DECIMAL'}[[int]$f.Type]
            if (!$type) {$type=[string]$f.Type}
            @{name=[string]$f.Name;type=[string]$type}
        })
        $tables += @{name=$tableName;fields=$fields}
    }
    foreach ($q in $db.QueryDefs) {
        if ($q.Name -notmatch '^(MSys|~)') { $queries += @{name=[string]$q.Name;sql=[string]$q.SQL} }
    }
    foreach ($r in $db.Relations) {
        foreach ($f in $r.Fields) {
            [void]$links.Add(@([string]$r.Table,[string]$f.Name,[string]$r.ForeignTable,[string]$f.ForeignName,[int]$r.Attributes))
        }
    }
    $meta = @{local=$local;links=$links;queries=$queries}
    if ($job.phase -eq 'meta' -and $job.preview) {
        $meta.forms = Read-ObjectNames 'Forms'
        $meta.reports = Read-ObjectNames 'Reports'
    }
    $db.Close()
    $db=$null
    if ($job.phase -eq 'meta') {
        $meta | ConvertTo-Json -Compress -Depth 6
        exit
    }
    $builder=[System.Data.OleDb.OleDbConnectionStringBuilder]::new()
    $builder['Data Source']=[string]$path
    $builder['Mode']='Read'
    foreach ($version in '16.0','12.0') {
        try {
            $builder.Provider="Microsoft.ACE.OLEDB.$version"
            $con=[System.Data.OleDb.OleDbConnection]::new([string]$builder.ConnectionString)
            $con.Open()
            break
        } catch { if ($version -eq '12.0') {throw} }
    }
    foreach ($t in $tables) {
        $name=([string]$t.name).Replace(']',']]')
        $t.rows=Read-Rows "SELECT TOP 100 * FROM [$name]" 100
    }
    try { $links=Read-Rows 'SELECT szReferencedObject,szReferencedColumn,szObject,szColumn,grbit FROM MSysRelationships' 4096 } catch { }
    $results=[Collections.ArrayList]::new()
    foreach ($sql in $job.sql) {
        try { [void]$results.Add((Read-Rows ([string]$sql) 1001)) }
        catch { [void]$results.Add(@{error=[string]$_.Exception.Message}) }
    }
    @{tables=$tables;links=$links;queries=$queries;results=$results;driver='OLEDB'} | ConvertTo-Json -Compress -Depth 6
} catch {
    @{error=[string]$_.Exception.Message} | ConvertTo-Json -Compress -Depth 6
} finally {
    if ($null -ne $db) {$db.Close()}
    if ($null -ne $con) {$con.Dispose()}
}
