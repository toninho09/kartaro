# Compiles the shaders of GPUI. The build from Linux has no fxc.exe. It prints the number of files: 16.
$ErrorActionPreference='Stop'
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
[ComImport, Guid("8BA5FB08-5195-40e2-AC58-0D989C3A0102"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IBlob { [PreserveSig] IntPtr GetBufferPointer(); [PreserveSig] UIntPtr GetBufferSize(); }
public static class D3 {
 [DllImport("d3dcompiler_47.dll", CharSet=CharSet.Unicode)]
 public static extern int D3DCompileFromFile(string file, IntPtr defs, IntPtr inc, [MarshalAs(UnmanagedType.LPStr)] string entry, [MarshalAs(UnmanagedType.LPStr)] string target, uint f1, uint f2, out IBlob code, out IBlob err);
 public static string Compile(string file, string entry, string target, string to){ IBlob c, e; int hr=D3DCompileFromFile(file,IntPtr.Zero,(IntPtr)1,entry,target,0x8000,0,out c,out e); if(hr<0) return "FAIL "+entry+" "+hr+" "+(e==null?"":System.Text.Encoding.ASCII.GetString(Bytes(e))); System.IO.File.WriteAllBytes(to,Bytes(c)); return null; }
 public static byte[] Bytes(IBlob b){ var n=(int)b.GetBufferSize(); var a=new byte[n]; Marshal.Copy(b.GetBufferPointer(),a,0,n); return a; }
}
'@
New-Item -ItemType Directory -Force C:\hlsl\out | Out-Null
foreach($m in 'quad','opaque_quad','shadow','path_tile','underline','monochrome_sprite','subpixel_sprite','polychrome_sprite'){ foreach($s in @(('vertex','vs'),('fragment','ps'))){
 [D3]::Compile('C:\hlsl\shaders.hlsl',"${m}_$($s[0])","$($s[1])_4_1","C:\hlsl\out\${m}_$($s[1]).cso")
}}
(Get-ChildItem C:\hlsl\out).Count
