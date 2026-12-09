# Live-Test des Netzwerkzugriffs ohne Gerät. Vorher: Ordner mit eigener config.json (api.port=47810, network.port=47811),
# 'goxlr-bridge serve-only --config <ordner>\config.json' starten. Passwörter siehe unten (nur Testordner!).
# Aufruf: powershell -File tools\lantest.ps1 -LanIp <eigene LAN-IP>; ohne Angabe wird die erste private IPv4-Adresse genommen.
param([string]$LanIp)
if (-not $LanIp) { $LanIp = (Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.IPAddress -match '^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)' } | Select-Object -First 1).IPAddress }
$d="$env:TEMP\gxb-lantest"
$tok=(Get-Content "$d\config.json" -Raw | ConvertFrom-Json).api.token
$L=@{Authorization="Bearer $tok"}; $base="http://127.0.0.1:47810"
function Rq($m,$u,$b,$h){ try{ $a=@{Method=$m;Uri=$u;Headers=$h;UseBasicParsing=$true}; if($b){$a.ContentType='application/json';$a.Body=($b|ConvertTo-Json -Compress)}; $r=Invoke-WebRequest @a; [pscustomobject]@{S=[int]$r.StatusCode;B=$r.Content;H=$r.Headers} }catch{ [pscustomobject]@{S=[int]$_.Exception.Response.StatusCode;B=$_.ErrorDetails.Message;H=$_.Exception.Response.Headers} } }
"viewer pw: " + (Rq POST "$base/api/network/password" @{role='viewer';password='nur-ansehen-pw-2'} $L).S
"enable: " + (Rq PUT "$base/api/network" @{enabled=$true} $L).S
Start-Sleep 7
$n=(Rq GET "$base/api/network" $null $L).B | ConvertFrom-Json
"listening: $($n.listening -join ',') errors: $($n.errors)"
$lan="http://${LanIp}:47811"
"anon UI:        " + (Rq GET "$lan/" $null @{}).S
"anon state:     " + (Rq GET "$lan/api/state" $null @{}).S
"bearer on LAN (must fail): " + (Rq GET "$lan/api/state" $null $L).S
"session anon:   " + (Rq GET "$lan/api/session" $null @{}).B
$h=[System.Net.Http.HttpClient]::new(); $rq=[System.Net.Http.HttpRequestMessage]::new("POST","$lan/api/login"); $rq.Headers.TryAddWithoutValidation("Host","evil.example")|Out-Null; $rq.Content=[System.Net.Http.StringContent]::new('{"password":"x"}',[Text.Encoding]::UTF8,"application/json"); "bad host login (403): " + [int]$h.SendAsync($rq).Result.StatusCode
"wrong pw:       " + (Rq POST "$lan/api/login" @{password='falsch12345'} @{Origin=$lan}).S
$ok=Rq POST "$lan/api/login" @{password='geheimes-passwort-1'} @{Origin=$lan}
"login admin:    $($ok.S) $($ok.B)"
$sc=[string]$ok.H['Set-Cookie']; "cookie: $sc"
$ck=($sc -split ';')[0]; $csrf=($ok.B|ConvertFrom-Json).csrf; $S=@{Cookie=$ck}
"state w/ session:  " + (Rq GET "$lan/api/state" $null $S).S
"write no csrf:     " + (Rq POST "$lan/api/actions" @{type='noop'} ($S+@{Origin=$lan})).S
"write no origin:   " + (Rq POST "$lan/api/actions" @{type='noop'} ($S+@{'X-CSRF-Token'=$csrf})).S
"write evil origin: " + (Rq POST "$lan/api/actions" @{type='noop'} ($S+@{'X-CSRF-Token'=$csrf;Origin='http://evil.example'})).S
"write ok:          " + (Rq POST "$lan/api/actions" @{type='noop'} ($S+@{'X-CSRF-Token'=$csrf;Origin=$lan})).S
"localonly /api/network: " + (Rq GET "$lan/api/network" $null $S).S
"localonly /api/system:  " + (Rq GET "$lan/api/system" $null $S).S
$v=Rq POST "$lan/api/login" @{password='nur-ansehen-pw-2'} @{Origin=$lan}
$vck=@{Cookie=(([string]$v.H['Set-Cookie'] -split ';')[0])}; $vcsrf=($v.B|ConvertFrom-Json).csrf
"viewer login:  $($v.S) $($v.B)"
"viewer read:   " + (Rq GET "$lan/api/state" $null $vck).S
"viewer write:  " + (Rq POST "$lan/api/actions" @{type='noop'} ($vck+@{'X-CSRF-Token'=$vcsrf;Origin=$lan})).S
"sessions: " + ((Rq GET "$base/api/network" $null $L).B | ConvertFrom-Json).sessions.Count
"logout: " + (Rq POST "$lan/api/logout" @{} ($S+@{'X-CSRF-Token'=$csrf;Origin=$lan})).S
"after logout: " + (Rq GET "$lan/api/state" $null $S).S

"--- lockout (5 wrong -> 429)"
$codes = 1..7 | ForEach-Object { (Rq POST "$lan/api/login" @{password='falsch12345'} @{Origin=$lan}).S }
"codes: $($codes -join ' ')"
$lk = Rq POST "$lan/api/login" @{password='geheimes-passwort-1'} @{Origin=$lan}
"right password while locked (429): $($lk.S) $($lk.B)"
