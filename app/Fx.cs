using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;

namespace VibePlayer;

/// <summary>Mica, acrílico y fuentes de la interfaz.</summary>
public static class Fx
{
    [StructLayout(LayoutKind.Sequential)] struct MARGINS { public int L, R, T, B; }
    [StructLayout(LayoutKind.Sequential)] struct ACCENT { public int State, Flags; public uint Color; public int Animation; }
    [StructLayout(LayoutKind.Sequential)] struct COMPOSITION { public int Attribute; public IntPtr Data; public int Size; }
    [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr h, int attr, ref int v, int size);
    [DllImport("dwmapi.dll")] static extern int DwmExtendFrameIntoClientArea(IntPtr h, ref MARGINS m);
    [DllImport("user32.dll")] static extern int SetWindowCompositionAttribute(IntPtr h, ref COMPOSITION c);
    [DllImport("user32.dll")] static extern IntPtr DefWindowProc(IntPtr h, int msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, int msg, IntPtr w, IntPtr l);

    const int Mica = 2, AcrylicType = 3;

    /// <summary>Mica necesita Windows 11 22H2; antes se usa un color sólido.</summary>
    public static bool Supported { get; } = Environment.OSVersion.Version.Build >= 22621;

    static void Backdrop(HwndSource source, int type)
    {
        int dark = 1, square = 1; // 1 = DWMWCP_DONOTROUND
        DwmSetWindowAttribute(source.Handle, 20, ref dark, 4);
        DwmSetWindowAttribute(source.Handle, 33, ref square, 4);
        if (!Supported) return;
        source.CompositionTarget.BackgroundColor = Colors.Transparent;
        var all = new MARGINS { L = -1, R = -1, T = -1, B = -1 };
        DwmExtendFrameIntoClientArea(source.Handle, ref all);
        DwmSetWindowAttribute(source.Handle, 38, ref type, 4);
        // Windows apaga el efecto en ventanas sin foco. Aquí el foco pasa a la capa de controles, así que se mantiene siempre.
        source.AddHook((IntPtr h, int msg, IntPtr w, IntPtr l, ref bool handled) =>
        {
            if (msg != 0x86) return IntPtr.Zero; // WM_NCACTIVATE
            handled = true;
            return DefWindowProc(h, msg, 1, -1);
        });
        // Una ventana que nunca tuvo el foco (la lista, los cristales) también debe empezar con el efecto encendido.
        SendMessage(source.Handle, 0x86, 1, -1);
    }

    /// <summary>Pone Mica de fondo en una ventana. Se llama desde el constructor.</summary>
    public static void UseMica(Window w)
    {
        w.Background = Supported ? Brushes.Transparent : new SolidColorBrush(Color.FromRgb(0x1B, 0x24, 0x2D));
        w.SetResourceReference(System.Windows.Controls.Control.FontFamilyProperty, "UiFont");
        w.SourceInitialized += (_, _) => Backdrop((HwndSource)PresentationSource.FromVisual(w), Mica);
    }

    /// <summary>Superficie acrílica sin contenido: desenfoca el video que tiene debajo.</summary>
    public static HwndSource Glass(IntPtr owner)
    {
        var s = new HwndSource(new HwndSourceParameters("Cristal de VibePlayer")
        {
            ParentWindow = owner, WindowStyle = unchecked((int)0x80000000), ExtendedWindowStyle = 0x08000080, // POPUP; NOACTIVATE | TOOLWINDOW
            Width = 1, Height = 1
        });
        s.RootVisual = new System.Windows.Controls.Border();
        Backdrop(s, AcrylicType);
        return s;
    }

    // --- Acrílico en menús, listas desplegables y avisos ---
    public static readonly DependencyProperty AcrylicProperty = DependencyProperty.RegisterAttached("Acrylic", typeof(bool), typeof(Fx),
        new PropertyMetadata(false, (d, e) => { if (e.NewValue is true) ((FrameworkElement)d).Loaded += (_, _) => Blur((Visual)d); }));
    public static bool GetAcrylic(DependencyObject d) => (bool)d.GetValue(AcrylicProperty);
    public static void SetAcrylic(DependencyObject d, bool v) => d.SetValue(AcrylicProperty, v);

    static void Blur(Visual v)
    {
        if (!Supported || PresentationSource.FromVisual(v) is not HwndSource s) return;
        var a = new ACCENT { State = 4, Flags = 0, Color = 0x99261D16 }; // ABGR
        int size = Marshal.SizeOf(a);
        var p = Marshal.AllocHGlobal(size);
        try
        {
            Marshal.StructureToPtr(a, p, false);
            var c = new COMPOSITION { Attribute = 19, Data = p, Size = size };
            SetWindowCompositionAttribute(s.Handle, ref c);
        }
        finally { Marshal.FreeHGlobal(p); }
    }

    // --- Fuentes ---
    public const string DefaultFont = "Google Sans";
    public static readonly string[] Fonts = [DefaultFont, "Segoe UI Variable (WinUI)", "Inter", "Geist", "Manrope", "Figtree", "DM Sans"];
    public static string FontFolder { get; } = Path.Combine(AppContext.BaseDirectory, "fonts");

    public static void UseFont(string name)
    {
        var folder = new Uri(FontFolder + Path.DirectorySeparatorChar);
        Application.Current.Resources["UiFont"] = name.StartsWith("Segoe")
            ? new FontFamily("Segoe UI Variable Text, Segoe UI Variable, Segoe UI")
            : new FontFamily(folder, $"./#{name}, Segoe UI");
    }
}
