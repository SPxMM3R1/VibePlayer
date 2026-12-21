using System.Globalization;
using System.Runtime.InteropServices;
using System.Text;

namespace VibePlayer;

/// <summary>Envoltorio mínimo de la API cliente de libmpv.</summary>
public sealed class Mpv : IDisposable
{
    const string Dll = "libmpv-2";
    const CallingConvention C = CallingConvention.Cdecl;
    [DllImport(Dll, CallingConvention = C)] static extern IntPtr mpv_create();
    [DllImport(Dll, CallingConvention = C)] static extern int mpv_initialize(IntPtr h);
    [DllImport(Dll, CallingConvention = C)] static extern void mpv_terminate_destroy(IntPtr h);
    [DllImport(Dll, CallingConvention = C)] static extern int mpv_set_option_string(IntPtr h, byte[] name, byte[] data);
    [DllImport(Dll, CallingConvention = C)] static extern int mpv_set_property_string(IntPtr h, byte[] name, byte[] data);
    [DllImport(Dll, CallingConvention = C)] static extern IntPtr mpv_get_property_string(IntPtr h, byte[] name);
    [DllImport(Dll, CallingConvention = C)] static extern void mpv_free(IntPtr data);
    [DllImport(Dll, CallingConvention = C)] static extern int mpv_command(IntPtr h, IntPtr[] args);
    [DllImport(Dll, CallingConvention = C)] static extern int mpv_observe_property(IntPtr h, ulong id, byte[] name, int format);
    [DllImport(Dll, CallingConvention = C)] static extern IntPtr mpv_wait_event(IntPtr h, double timeout);
    [DllImport(Dll, CallingConvention = C)] static extern void mpv_wakeup(IntPtr h);
    [DllImport(Dll, CallingConvention = C)] static extern IntPtr mpv_error_string(int error);

    [StructLayout(LayoutKind.Sequential)] struct Event { public int Id, Error; public ulong Reply; public IntPtr Data; }
    [StructLayout(LayoutKind.Sequential)] struct PropertyEvent { public IntPtr Name; public int Format; public IntPtr Data; }
    [StructLayout(LayoutKind.Sequential)] struct EndFile { public int Reason, Error; }

    readonly IntPtr h;
    Thread? loop;
    volatile bool stop;

    public event Action<string, string?>? PropertyChanged;
    public event Action? FileLoaded;
    /// <summary>Texto del error si el archivo no se pudo abrir.</summary>
    public event Action<string>? FileFailed;

    public Mpv()
    {
        h = mpv_create();
        if (h == IntPtr.Zero) throw new InvalidOperationException("No se pudo iniciar libmpv.");
    }

    static byte[] U(string s) => Encoding.UTF8.GetBytes(s + "\0");

    public int Option(string name, string value) => mpv_set_option_string(h, U(name), U(value));

    public void Initialize()
    {
        int r = mpv_initialize(h);
        if (r < 0) throw new InvalidOperationException("libmpv: " + ErrorText(r));
        loop = new Thread(Loop) { IsBackground = true, Name = "libmpv" };
        loop.Start();
    }

    public void Observe(params string[] names)
    {
        foreach (var n in names) mpv_observe_property(h, 0, U(n), 1);
    }

    public int Set(string name, string value) => mpv_set_property_string(h, U(name), U(value));
    public int Set(string name, bool value) => Set(name, value ? "yes" : "no");
    public int Set(string name, double value) => Set(name, value.ToString("0.######", CultureInfo.InvariantCulture));

    public string? Get(string name)
    {
        var p = mpv_get_property_string(h, U(name));
        if (p == IntPtr.Zero) return null;
        try { return Marshal.PtrToStringUTF8(p); } finally { mpv_free(p); }
    }

    public static double Number(string? s) =>
        double.TryParse(s, NumberStyles.Float, CultureInfo.InvariantCulture, out var v) ? v : 0;

    public int Command(params string[] args)
    {
        var ptrs = new IntPtr[args.Length + 1];
        try
        {
            for (int i = 0; i < args.Length; i++) ptrs[i] = Marshal.StringToCoTaskMemUTF8(args[i]);
            return mpv_command(h, ptrs);
        }
        finally { foreach (var p in ptrs) Marshal.FreeCoTaskMem(p); }
    }

    static string ErrorText(int code) => Marshal.PtrToStringUTF8(mpv_error_string(code)) ?? code.ToString();

    void Loop()
    {
        while (!stop)
        {
            var e = Marshal.PtrToStructure<Event>(mpv_wait_event(h, -1));
            switch (e.Id)
            {
                case 1: return; // MPV_EVENT_SHUTDOWN
                case 7: // MPV_EVENT_END_FILE; motivo 4 = error
                    var end = Marshal.PtrToStructure<EndFile>(e.Data);
                    if (end.Reason == 4) FileFailed?.Invoke(ErrorText(end.Error));
                    break;
                case 8: FileLoaded?.Invoke(); break;
                case 22:
                    var p = Marshal.PtrToStructure<PropertyEvent>(e.Data);
                    string? value = p.Format == 1 ? Marshal.PtrToStringUTF8(Marshal.ReadIntPtr(p.Data)) : null;
                    PropertyChanged?.Invoke(Marshal.PtrToStringUTF8(p.Name)!, value);
                    break;
            }
        }
    }

    public void Dispose()
    {
        if (stop) return;
        stop = true;
        mpv_wakeup(h);
        loop?.Join(2000);
        mpv_terminate_destroy(h);
    }
}
