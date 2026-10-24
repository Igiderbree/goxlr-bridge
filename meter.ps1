# Read-only: measures the peak of active capture endpoints whose name matches $Match for
# $Seconds (default 5) and prints the maximum seen per endpoint (0.0 .. 1.0).
param([string]$Match='Chat Mic',[int]$Seconds=5)
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class M {
  [ComImport,Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class Enumerator {}
  [ComImport,Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IEnum { int EnumAudioEndpoints(int flow,int mask,out IColl c); }
  [ComImport,Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IColl { int GetCount(out int n); int Item(int i,out IDev d); }
  [ComImport,Guid("D666063F-1587-4E43-81F1-B948E807363F"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IDev { int Activate(ref Guid id,int ctx,IntPtr p,[MarshalAs(UnmanagedType.IUnknown)] out object o); int OpenPropertyStore(int a,out IProps p); }
  [ComImport,Guid("886d8eeb-8cf2-4446-8d02-cdba1dbdcf99"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IProps { int GetCount(out int c); int GetAt(int i,out PK k); int GetValue(ref PK k,out PV v); }
  [StructLayout(LayoutKind.Sequential)] struct PK { public Guid g; public int pid; }
  [StructLayout(LayoutKind.Explicit,Size=24)] struct PV { [FieldOffset(0)] public ushort vt; [FieldOffset(8)] public IntPtr p; }
  [ComImport,Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface IMeter { int GetPeakValue(out float v); }
  [DllImport("ole32.dll")] static extern int PropVariantClear(ref PV v);
  public static List<string> Run(string rx,int secs){
    var res=new List<string>(); var e=(IEnum)new Enumerator(); IColl c; e.EnumAudioEndpoints(1,1,out c); int n; c.GetCount(out n);
    var devs=new List<object[]>();
    for(int i=0;i<n;i++){ IDev d; c.Item(i,out d); IProps ps; d.OpenPropertyStore(0,out ps);
      var k=new PK{g=new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"),pid=2}; PV v; ps.GetValue(ref k,out v);
      string name=Marshal.PtrToStringUni(v.p); PropVariantClear(ref v);
      if(!System.Text.RegularExpressions.Regex.IsMatch(name??"",rx)) continue;
      var g=new Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"); object o; d.Activate(ref g,23,IntPtr.Zero,out o);
      devs.Add(new object[]{name,(IMeter)o,0f}); }
    var end=DateTime.Now.AddSeconds(secs);
    while(DateTime.Now<end){ foreach(var x in devs){ float p; ((IMeter)x[1]).GetPeakValue(out p); if(p>(float)x[2]) x[2]=p; } System.Threading.Thread.Sleep(20); }
    foreach(var x in devs) res.Add(string.Format(System.Globalization.CultureInfo.InvariantCulture,"{0}: max {1:0.0000}",x[0],x[2]));
    if(devs.Count==0) res.Add("no active capture endpoint matches '"+rx+"' ("+n+" active endpoints seen)");
    return res;
  }
}
'@
[M]::Run($Match,$Seconds)
