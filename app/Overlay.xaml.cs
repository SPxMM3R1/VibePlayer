using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;

namespace VibePlayer;

/// <summary>Ventana transparente que va sobre el video y contiene los controles.</summary>
public partial class Overlay : Window
{
    const string PlayShape = "M8 4.5L23 14L8 23.5Z", PauseShape = "M7 5H12V23H7ZM16 5H21V23H16Z",
        ShotShape = "M3 7H9L11 4H17L19 7H25V23H3ZM14 9.5A5.5 5.5 0 1 0 14 20.5A5.5 5.5 0 1 0 14 9.5Z";
    readonly Player player;
    readonly MainWindow main;
    readonly DispatcherTimer hide = new() { Interval = TimeSpan.FromSeconds(2.5) }, osd = new() { Interval = TimeSpan.FromSeconds(1.2) }, info = new() { Interval = TimeSpan.FromSeconds(1) };
    Point lastMouse, pressed;
    bool mayDrag;

    public Overlay(Player player, MainWindow main)
    {
        InitializeComponent();
        this.player = player; this.main = main;
        player.Changed += Refresh;
        player.Notice += Show;
        player.Opened += ShowPanel;

        BPlay.Click += (_, _) => { if (!player.Loaded && player.Items.Count == 0) main.OpenFiles(); else player.Toggle(); };
        BStop.Click += (_, _) => player.Stop();
        BPrev.Click += (_, _) => player.Previous();
        BNext.Click += (_, _) => player.Next();
        BFrame.Click += (_, _) => player.Frame();
        BList.Click += (_, _) => main.ToggleList();
        BLoop.Click += (_, _) => player.ToggleLoop();
        BInfo.Click += (_, _) => ToggleInfo();
        BShot.Click += (_, _) => player.Capture();
        BSubs.Click += (_, _) => player.ToggleSubs();
        BMute.Click += (_, _) => player.ToggleMute();
        BBoost.Click += (_, _) => Toggle(Boosts);
        BVolume.Click += (_, _) => Toggle(VolumeBox);

        Volume.Maximum = 100;
        Volume.Picked += (v, _) => player.SetVolume(v);
        Seek.Picked += (v, dragging) => player.SeekTo(v, dragging);
        Seek.Hovered += t =>
        {
            Hint.Visibility = t is null || !player.Loaded ? Visibility.Collapsed : Visibility.Visible;
            if (t is null) return;
            HintText.Text = Time(t.Value);
            Hint.Margin = new Thickness(Math.Clamp(Mouse.GetPosition(this).X - 26, 4, Math.Max(4, ActualWidth - 60)), 0, 0, 92);
        };
        AddBoost("Movimiento más fluido", s => s.Smooth, (s, v) => s.Smooth = v);
        AddBoost("Realce de detalle", s => s.Detail, (s, v) => s.Detail = v);
        AddBoost("Realce de luz", s => s.Light, (s, v) => s.Light = v);
        AddBoost("Refuerzo de audio", s => s.AudioBoost, (s, v) => s.AudioBoost = v);

        hide.Tick += (_, _) => { if (!Panel.IsMouseOver && !Busy) HidePanel(); };
        osd.Tick += (_, _) => { osd.Stop(); Osd.Visibility = Visibility.Collapsed; };
        info.Tick += (_, _) => InfoText.Text = player.Details();
        MouseLeave += (_, _) => { if (!Busy) HidePanel(); };
        DragOver += (_, e) => { e.Effects = e.Data.GetDataPresent(DataFormats.FileDrop) ? DragDropEffects.Copy : DragDropEffects.None; e.Handled = true; };
        Drop += (_, e) => { if (e.Data.GetData(DataFormats.FileDrop) is string[] f) player.Open(f); };
        MouseRightButtonUp += (_, e) => { e.Handled = true; OpenMenu(); };
        MouseWheel += (_, e) => StepVolume(e.Delta > 0 ? 5 : -5);
        // Cerrar con Alt+F4 desde los controles cierra toda la aplicación.
        Closing += (_, e) => { if (main.IsVisible && !closing) { e.Cancel = true; closing = true; Dispatcher.BeginInvoke(main.Close); } };
        glass = new UIElement[] { Panel, Boosts, VolumeBox, Info, Osd }.ToDictionary(e => (FrameworkElement)e, _ => (HwndSource?)null);
        LayoutUpdated += (_, _) => PlaceGlass();
        Closed += (_, _) => { foreach (var g in glass.Values) g?.Dispose(); glass.Clear(); };
        Refresh();
    }
    bool closing;

    // --- Cristal: una superficie acrílica detrás de cada panel, entre el video y los controles ---
    readonly Dictionary<FrameworkElement, HwndSource?> glass;
    readonly Dictionary<FrameworkElement, (int, int, int, int)> glassAt = [];
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);

    public void PlaceGlass()
    {
        if (!Fx.Supported || !IsVisible || closing || PresentationSource.FromVisual(this) is not HwndSource me) return;
        bool shown = main.WindowState != WindowState.Minimized;
        foreach (var (e, g) in glass.ToList())
        {
            (int, int, int, int) at = default;
            if (shown && e.IsVisible && e.ActualWidth > 0)
            {
                Point a = e.PointToScreen(new Point()), b = e.PointToScreen(new Point(e.ActualWidth, e.ActualHeight));
                at = ((int)Math.Round(a.X), (int)Math.Round(a.Y), (int)Math.Round(b.X - a.X), (int)Math.Round(b.Y - a.Y));
            }
            if (glassAt.GetValueOrDefault(e) == at) continue;
            glassAt[e] = at;
            if (at == default) { SetWindowPos(g!.Handle, IntPtr.Zero, 0, 0, 0, 0, 0x0097); continue; } // ocultar
            var w = g ?? (glass[e] = Fx.Glass(new WindowInteropHelper(main).Handle));
            SetWindowPos(w!.Handle, me.Handle, at.Item1, at.Item2, at.Item3, at.Item4, 0x0050); // mostrar justo debajo de los controles, sin activar
        }
    }

    bool Busy => !player.Loaded || Seek.Dragging || Volume.Dragging || Boosts.IsVisible || VolumeBox.IsVisible;
    public static string Time(double s) { var t = TimeSpan.FromSeconds(Math.Max(0, s)); return $"{(int)t.TotalHours}:{t.Minutes:00}:{t.Seconds:00}"; }

    void AddBoost(string name, Func<Settings, bool> get, Action<Settings, bool> set)
    {
        var c = new CheckBox { Content = name, IsChecked = get(player.Settings), Height = 38, Focusable = false };
        AutomationProperties.SetName(c, name);
        void Update() { set(player.Settings, c.IsChecked == true); player.Apply(); player.Settings.Save(); }
        c.Checked += (_, _) => Update();
        c.Unchecked += (_, _) => Update();
        BoostList.Children.Add(c);
    }

    void Toggle(UIElement e)
    {
        bool open = !e.IsVisible;
        Boosts.Visibility = VolumeBox.Visibility = Visibility.Collapsed;
        if (open) e.Visibility = Visibility.Visible;
        Refresh();
    }

    public void ToggleInfo()
    {
        if (!player.Loaded) return;
        bool on = !Info.IsVisible;
        Info.Visibility = on ? Visibility.Visible : Visibility.Collapsed;
        if (on) { InfoText.Text = player.Details(); info.Start(); } else info.Stop();
        Refresh();
    }

    public void StepVolume(double d)
    {
        double v = Math.Clamp(player.Volume + d, 0, 100);
        player.SetVolume(v);
        Show($"Volumen {v:0} %");
    }

    void ShowPanel()
    {
        Panel.Visibility = Visibility.Visible;
        Cursor = null;
        hide.Stop(); hide.Start();
    }
    void HidePanel()
    {
        if (!player.Loaded) return;
        hide.Stop();
        Panel.Visibility = Visibility.Collapsed;
        if (main.Fullscreen && IsMouseOver) Cursor = Cursors.None;
    }

    void Show(string what)
    {
        string? shape = what switch { "play" => PlayShape, "pause" => PauseShape, "shot" => ShotShape, _ => null };
        OsdIcon.Visibility = shape is null ? Visibility.Collapsed : Visibility.Visible;
        OsdText.Text = shape is null ? what : "";
        OsdText.Visibility = shape is null ? Visibility.Visible : Visibility.Collapsed;
        if (shape is not null) OsdPath.Data = Geometry.Parse(shape);
        Osd.Visibility = Visibility.Visible;
        osd.Stop(); osd.Start();
    }

    public void Refresh()
    {
        bool on = player.Loaded;
        Idle.Visibility = on ? Visibility.Collapsed : Visibility.Visible;
        LeftButtons.Visibility = on ? Visibility.Visible : Visibility.Collapsed;
        if (!on) { Panel.Visibility = Visibility.Visible; Info.Visibility = Visibility.Collapsed; info.Stop(); Cursor = null; }
        PlayIcon.Data = Geometry.Parse(on && !player.Paused ? PauseShape : PlayShape);
        Seek.Maximum = player.Duration;
        Seek.Value = player.Time;
        Clock.Text = $"{Time(player.Time)} / {Time(player.Duration)}";
        Volume.Value = player.Muted ? 0 : player.Volume;
        VolumeText.Text = player.Muted ? "0" : player.Volume.ToString("0");
        Brush accent = (Brush)FindResource("Accent"), soft = (Brush)FindResource("Soft"), dim = (Brush)FindResource("Dim");
        BInfo.Foreground = Info.IsVisible ? accent : dim;
        BSubs.Foreground = player.SubsVisible ? accent : dim;
        BLoop.Foreground = player.Loop ? accent : dim;
        BVolume.Foreground = player.Muted ? accent : dim;
        BMute.Foreground = player.Muted ? accent : soft;
        BBoost.Foreground = Boosts.IsVisible ? accent : soft;
        BList.Foreground = main?.ListOpen == true ? accent : soft;
    }

    // --- Ratón: mover, cambiar de tamaño y pantalla completa ---
    int Edge(Point p)
    {
        if (main.WindowState == WindowState.Maximized) return 0;
        const double m = 6;
        bool l = p.X < m, r = p.X > ActualWidth - m, b = p.Y > ActualHeight - m;
        return b ? l ? 16 : r ? 17 : 15 : l ? 10 : r ? 11 : 0;
    }

    protected override void OnPreviewMouseMove(MouseEventArgs e)
    {
        var p = e.GetPosition(this);
        if ((p - lastMouse).Length > 1) { lastMouse = p; ShowPanel(); }
        if (e.LeftButton == MouseButtonState.Released) Cursor = Edge(p) switch { 10 or 11 => Cursors.SizeWE, 15 => Cursors.SizeNS, 16 => Cursors.SizeNESW, 17 => Cursors.SizeNWSE, _ => null };
        else if (mayDrag && (p - pressed).Length > 5) { mayDrag = false; main.NativeDrag(2); }
        base.OnPreviewMouseMove(e);
    }

    protected override void OnPreviewMouseLeftButtonDown(MouseButtonEventArgs e)
    {
        int edge = Edge(e.GetPosition(this));
        if (edge != 0) { e.Handled = true; main.NativeDrag(edge); return; }
        base.OnPreviewMouseLeftButtonDown(e);
    }

    protected override void OnMouseLeftButtonDown(MouseButtonEventArgs e)
    {
        if (Panel.IsMouseOver || Boosts.IsMouseOver || VolumeBox.IsMouseOver) return;
        if (Boosts.IsVisible || VolumeBox.IsVisible) { Boosts.Visibility = VolumeBox.Visibility = Visibility.Collapsed; Refresh(); return; }
        if (e.ClickCount == 2) { mayDrag = false; main.ToggleFullscreen(); return; }
        pressed = e.GetPosition(this);
        mayDrag = !main.Fullscreen;
    }
    protected override void OnMouseLeftButtonUp(MouseButtonEventArgs e) => mayDrag = false;

    // --- Menú contextual ---
    public void OpenMenu() => BuildMenu().IsOpen = true;

    ContextMenu BuildMenu()
    {
        var menu = new ContextMenu { PlacementTarget = this, Placement = System.Windows.Controls.Primitives.PlacementMode.MousePoint };
        bool on = player.Loaded;
        MenuItem Item(string text, string key, Action run, bool enabled = true, bool check = false)
        {
            var i = new MenuItem { Header = text, InputGestureText = key, IsEnabled = enabled, IsChecked = check };
            i.Click += (_, _) => Dispatcher.BeginInvoke(run);
            return i;
        }
        MenuItem Group(string text, IEnumerable<MenuItem> items)
        {
            var g = new MenuItem { Header = text };
            foreach (var i in items) g.Items.Add(i);
            g.IsEnabled = g.Items.Count > 0;
            return g;
        }
        var tracks = on ? player.Tracks() : [];
        IEnumerable<MenuItem> Of(string type) => tracks.Where(t => t.Type == type).Select(t => Item(t.Label, "", () => player.Select(type, t.Id), check: t.Selected));
        var subs = Of("sub").ToList();
        if (on) subs.Add(Item("Cargar desde archivo…", "", LoadSubtitle));

        menu.Items.Add(Item("Abrir…", "Ctrl+O", main.OpenFiles));
        menu.Items.Add(new Separator());
        menu.Items.Add(Item(on && !player.Paused ? "Pausa" : "Reproducir", "Espacio", player.Toggle, on || player.Items.Count > 0));
        menu.Items.Add(Item("Detener", "S", player.Stop, on));
        menu.Items.Add(Item("Anterior", "Re Pág", player.Previous, player.Index > 0));
        menu.Items.Add(Item("Siguiente", "Av Pág", player.Next, player.Index + 1 < player.Items.Count));
        menu.Items.Add(Group("Capítulo", on ? player.Chapters().Select((c, n) => Item(c, "", () => player.Chapter(n))) : []));
        menu.Items.Add(new Separator());
        menu.Items.Add(Group("Pista de audio", Of("audio")));
        menu.Items.Add(Group("Subtítulos", subs));
        menu.Items.Add(Group("Pista de vídeo", Of("video")));
        menu.Items.Add(new Separator());
        menu.Items.Add(Item("Información", "I", ToggleInfo, on));
        menu.Items.Add(Item("Pantalla completa", "Entrar", main.ToggleFullscreen, check: main.Fullscreen));
        menu.Items.Add(Item("Rotar", "R", player.Rotate, on));
        menu.Items.Add(Item("Configuración", "Ctrl+S", main.OpenSettings));
        menu.Items.Add(new Separator());
        menu.Items.Add(Item("Salir", "Alt+F4", main.Close));
        return menu;
    }

    void LoadSubtitle()
    {
        var d = new Microsoft.Win32.OpenFileDialog { Title = "Cargar subtítulos", Filter = "Subtítulos|*.srt;*.ass;*.ssa;*.sub;*.vtt;*.sup|Todos los archivos|*.*" };
        if (d.ShowDialog(this) == true) player.AddSubtitle(d.FileName);
    }
}
