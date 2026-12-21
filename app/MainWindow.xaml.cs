using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;

namespace VibePlayer;

public partial class MainWindow : Window
{
    readonly Player player;
    readonly Overlay overlay;
    PlaylistWindow? list;
    bool fullscreen;
    WindowState before;
    IntPtr handle, videoHandle;

    public bool Fullscreen => fullscreen;

    public MainWindow(string[] args)
    {
        InitializeComponent();
        Fx.UseMica(this);
        var settings = Settings.Load();
        Fx.UseFont(settings.UiFont);
        player = new Player(settings, Dispatcher);
        overlay = new Overlay(player, this);
        Topmost = settings.OnTop;
        Min.Click += (_, _) => WindowState = WindowState.Minimized;
        Max.Click += (_, _) => ToggleMaximize();
        Shut.Click += (_, _) => Close();
        Video.Ready += h => { videoHandle = h; player.Attach(h); };
        PreviewKeyDown += OnKey;
        overlay.PreviewKeyDown += OnKey;
        player.ListChanged += UpdateCaption;
        player.Changed += UpdateCaption;
        player.Changed += UpdateStage;
        player.Opened += () => { if (player.Settings.PlayFullscreen && !fullscreen) ToggleFullscreen(); };
        LocationChanged += (_, _) => PlaceOverlay();
        Video.LayoutUpdated += (_, _) => PlaceOverlay();
        StateChanged += (_, _) => PlaceOverlay();
        ContentRendered += (_, _) =>
        {
            overlay.Owner = this;
            overlay.Show();
            PlaceOverlay();
            if (args.Length > 0) player.Open(args);
            if (settings.AppFullscreen) ToggleFullscreen();
        };
        Closing += (_, _) => { list?.Close(); overlay.Close(); player.Dispose(); };
        UpdateCaption();
        UpdateStage();
    }

    /// <summary>Sin video se oculta la superficie negra para que se vea Mica.</summary>
    void UpdateStage()
    {
        var v = player.Loaded ? Visibility.Visible : Visibility.Hidden;
        if (Video.Visibility == v && Stage.Background is not null) return;
        Video.Visibility = v;
        Stage.Background = player.Loaded ? Brushes.Black : Brushes.Transparent;
    }

    void UpdateCaption()
    {
        string? name = player.Loaded && player.Current is { } c ? (c.Contains("://") ? c : Path.GetFileName(c)) : null;
        string title = name is null ? "VibePlayer" : $"{name} - VibePlayer";
        if (Title == title && Caption.Text.Length > 0) return;
        Title = title;
        Caption.Text = name ?? "VibePlayer";
    }

    public void ToggleMaximize()
    {
        if (fullscreen) { ToggleFullscreen(); return; }
        WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;
    }

    public void ToggleFullscreen()
    {
        fullscreen = !fullscreen;
        TitleRow.Height = new GridLength(fullscreen ? 0 : 28);
        TitleBar.Visibility = fullscreen ? Visibility.Collapsed : Visibility.Visible;
        if (fullscreen)
        {
            before = WindowState;
            // Volver a maximizar hace que Windows pregunte otra vez por el tamaño (WM_GETMINMAXINFO).
            if (WindowState == WindowState.Maximized) WindowState = WindowState.Normal;
            WindowState = WindowState.Maximized;
        }
        else
        {
            WindowState = WindowState.Normal;
            if (before == WindowState.Maximized) WindowState = WindowState.Maximized;
        }
        overlay.Refresh();
    }

    public void ToggleList()
    {
        if (list is not null) { list.Close(); return; }
        list = new PlaylistWindow(player) { Owner = this };
        list.PreviewKeyDown += OnKey;
        list.Closed += (_, _) => { list = null; overlay.Refresh(); };
        list.Left = Math.Min(Left + ActualWidth + 10, SystemParameters.VirtualScreenLeft + SystemParameters.VirtualScreenWidth - 370);
        list.Top = Top;
        list.Show();
        overlay.Refresh();
    }
    public bool ListOpen => list is not null;

    public void OpenSettings()
    {
        var old = player.Settings;
        var w = new SettingsWindow(old.Clone(), Use) { Owner = overlay.IsVisible ? overlay : this };
        if (w.ShowDialog() == true) player.Settings.Save();
        else Use(old);
    }

    void Use(Settings s)
    {
        player.Settings = s;
        Topmost = s.OnTop;
        Fx.UseFont(s.UiFont);
        player.Apply();
        overlay.Refresh();
    }

    public void OpenFiles()
    {
        var d = new Microsoft.Win32.OpenFileDialog
        {
            Multiselect = true,
            Title = "Abrir video",
            Filter = "Video y audio|" + string.Join(";", Player.Extensions.Select(x => "*" + x)) + "|Todos los archivos|*.*"
        };
        if (d.ShowDialog(this) == true) player.Open(d.FileNames);
    }

    void OnKey(object sender, KeyEventArgs e)
    {
        bool ctrl = Keyboard.Modifiers == ModifierKeys.Control;
        if (Keyboard.Modifiers is not (ModifierKeys.None or ModifierKeys.Control)) return;
        int step = player.Settings.StepSeconds;
        Action? a = (ctrl, e.Key) switch
        {
            (true, Key.O) => OpenFiles,
            (true, Key.S) => OpenSettings,
            (false, Key.Space) => player.Toggle,
            (false, Key.S) => player.Stop,
            (false, Key.PageUp) => player.Previous,
            (false, Key.PageDown) => player.Next,
            (false, Key.Left) => () => player.Seek(-step),
            (false, Key.Right) => () => player.Seek(step),
            (false, Key.Up) => () => overlay.StepVolume(5),
            (false, Key.Down) => () => overlay.StepVolume(-5),
            (false, Key.OemPeriod) => player.Frame,
            (false, Key.Enter) or (false, Key.F) => ToggleFullscreen,
            (false, Key.Escape) => fullscreen ? ToggleFullscreen : null,
            (false, Key.I) => overlay.ToggleInfo,
            (false, Key.R) => player.Rotate,
            (false, Key.M) => player.ToggleMute,
            (false, Key.L) => ToggleList,
            (false, Key.C) => player.Capture,
            (false, Key.V) => player.ToggleSubs,
            (false, Key.Apps) => overlay.OpenMenu,
            _ => null
        };
        if (a is null) return;
        e.Handled = true;
        a();
    }

    // --- Win32 ---
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct MINMAXINFO { public POINT Reserved, MaxSize, MaxPos, MinTrack, MaxTrack; }
    [StructLayout(LayoutKind.Sequential)] struct MONITORINFO { public int Size; public RECT Monitor, Work; public int Flags; }
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr h, int flags);
    [DllImport("user32.dll")] static extern bool GetMonitorInfo(IntPtr m, ref MONITORINFO i);
    [DllImport("user32.dll")] static extern bool ReleaseCapture();
    [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, int msg, IntPtr w, IntPtr l);

    protected override void OnSourceInitialized(EventArgs e)
    {
        base.OnSourceInitialized(e);
        handle = new WindowInteropHelper(this).Handle;
        HwndSource.FromHwnd(handle)!.AddHook(Hook);
    }

    /// <summary>Mueve o cambia de tamaño la ventana como si se hubiera pulsado su borde (código HT* de Windows).</summary>
    public void NativeDrag(int hit) { ReleaseCapture(); SendMessage(handle, 0xA1, hit, IntPtr.Zero); }

    RECT placed;
    void PlaceOverlay()
    {
        if (!overlay.IsVisible || WindowState == WindowState.Minimized || !GetWindowRect(videoHandle, out var r) || r.Equals(placed)) return;
        placed = r;
        SetWindowPos(new WindowInteropHelper(overlay).Handle, IntPtr.Zero, r.L, r.T, r.R - r.L, r.B - r.T, 0x0014); // sin activar ni cambiar el orden
        overlay.PlaceGlass();
    }

    IntPtr Hook(IntPtr h, int msg, IntPtr w, IntPtr l, ref bool handled)
    {
        if (msg != 0x24) return IntPtr.Zero; // WM_GETMINMAXINFO
        var m = new MONITORINFO { Size = Marshal.SizeOf<MONITORINFO>() };
        if (!GetMonitorInfo(MonitorFromWindow(h, 2), ref m)) return IntPtr.Zero;
        var info = Marshal.PtrToStructure<MINMAXINFO>(l);
        var area = fullscreen ? m.Monitor : m.Work;
        info.MaxPos = new() { X = area.L - m.Monitor.L, Y = area.T - m.Monitor.T };
        info.MaxSize = info.MaxTrack = new() { X = area.R - area.L, Y = area.B - area.T };
        double k = VisualTreeHelper.GetDpi(this).DpiScaleX;
        info.MinTrack = new() { X = (int)(MinWidth * k), Y = (int)(MinHeight * k) };
        info.MaxTrack = new() { X = Math.Max(info.MaxTrack.X, 32000), Y = Math.Max(info.MaxTrack.Y, 32000) };
        Marshal.StructureToPtr(info, l, false);
        handled = true;
        return IntPtr.Zero;
    }
}
