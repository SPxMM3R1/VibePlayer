using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;

namespace VibePlayer;

/// <summary>Configuración. Los cambios se ven al momento; Cancelar los deshace.</summary>
public class SettingsWindow : Window
{
    readonly Settings s;
    readonly Action<Settings> changed;
    readonly Grid body = new() { Margin = new(10, 8, 10, 0), Background = B("#33000000") };
    readonly List<Button> tabs = [];
    static SolidColorBrush B(string c) => new((Color)ColorConverter.ConvertFromString(c));

    public SettingsWindow(Settings settings, Action<Settings> changed)
    {
        s = settings; this.changed = changed;
        Title = "Configuración de VibePlayer"; Width = 838; Height = 518; WindowStyle = WindowStyle.None; ResizeMode = ResizeMode.NoResize; ShowInTaskbar = false;
        WindowStartupLocation = WindowStartupLocation.CenterOwner; Foreground = (Brush)FindResource("Ink");
        Fx.UseMica(this); FontSize = 13;
        System.Windows.Shell.WindowChrome.SetWindowChrome(this, new() { CaptionHeight = 0, ResizeBorderThickness = new(0), GlassFrameThickness = new(-1), UseAeroCaptionButtons = false });
        UseLayoutRounding = true;
        PreviewKeyDown += (_, e) => { if (e.Key == Key.Escape) Close(); };

        var root = new Grid();
        foreach (var h in new[] { new GridLength(36), new(92), new(1, GridUnitType.Star), new(52) }) root.RowDefinitions.Add(new() { Height = h });
        void Put(UIElement e, int row) { Grid.SetRow(e, row); root.Children.Add(e); }

        var head = new DockPanel { Background = Brushes.Transparent };
        var x = new IconButton { Data = Geometry.Parse("M4 4L18 18M18 4L4 18"), Outline = true, IconSize = 12, Width = 46, Height = 30, VerticalAlignment = VerticalAlignment.Top };
        AutomationProperties.SetName(x, "Cerrar configuración");
        x.Click += (_, _) => Close();
        DockPanel.SetDock(x, Dock.Right);
        head.Children.Add(x);
        head.Children.Add(new TextBlock { Text = "Configuración", Foreground = B("#A5B1BA"), Margin = new(14, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center });
        head.MouseLeftButtonDown += (_, _) => DragMove();
        Put(head, 0);

        var strip = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Bottom, Margin = new(5) };
        void Tab(string name, string icon, Func<(UIElement[], UIElement[])> page)
        {
            var g = new Grid { Width = 84, Height = 54 };
            g.Children.Add(new Viewbox { Width = 25, Height = 25, HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Top, Child = new Canvas { Width = 24, Height = 24, Children = { new System.Windows.Shapes.Path { Data = Geometry.Parse(icon), Fill = Brushes.White } } } });
            g.Children.Add(new TextBlock { Text = name, VerticalAlignment = VerticalAlignment.Bottom });
            var b = new Button { Content = g, Width = 97, Height = 65, Margin = new(0, 0, 4, 0), Style = (Style)FindResource("FlatButton") };
            AutomationProperties.SetName(b, name);
            tabs.Add(b);
            b.Click += (_, _) => { foreach (var t in tabs) t.Background = B(t == b ? "#E5265B" : "#1FFFFFFF"); Fill(page()); };
            strip.Children.Add(b);
        }
        const string gear = "M10 1H14L14.7 4.2L17.2 5.2L20 3.6L22.4 7L20.2 9.3V12L22.8 14L21 17.5L17.8 17.2L15.6 19L15 22.5H10.5L9 19.3L6.7 18L3.5 19L1.5 15.5L3.9 13V10.5L1.3 8.2L3.3 4.8L6.6 5.4L9 4ZM12 8A4 4 0 1 0 12 16A4 4 0 1 0 12 8Z";
        Tab("General", gear, () => (
            [Head("Apariencia"), Pick("Fuente de la aplicación:", Fx.Fonts, s.UiFont, v => s.UiFont = v),
             Head("Configuración general"), Check("Siempre visible", s.OnTop, v => s.OnTop = v), Check("Iniciar la aplicación en pantalla completa", s.AppFullscreen, v => s.AppFullscreen = v),
             Head("Capturar fotograma"), Folder()],
            [Head("Reproducir"), Check("Pasar solo al siguiente video", s.AutoNext, v => s.AutoNext = v), Check("Reanudar donde quedó", s.Resume, v => s.Resume = v),
             Check("Iniciar la reproducción en pantalla completa", s.PlayFullscreen, v => s.PlayFullscreen = v), Check("Búsqueda exacta (más lenta)", s.ExactSeek, v => s.ExactSeek = v),
             Pick("Paso para adelantar:", ["5 s", "10 s", "30 s"], s.Step, v => s.Step = v)]));
        Tab("Vídeo", "M1 4H23V20H1ZM7 6V18H17V6ZM3 6V8H5V6ZM3 11V13H5V11ZM3 16V18H5V16ZM19 6V8H21V6ZM19 11V13H21V11ZM19 16V18H21V16Z", () => (
            [Head("Aceleración de hardware"), Check("Decodificar con la tarjeta gráfica", s.Hardware, v => s.Hardware = v),
             Head("Desentrelazar"), Pick("Modo:", ["Auto", "Desactivar"], s.Deinterlace, v => s.Deinterlace = v)],
            [Head("Proyección"), Pick("Formato de imagen:", ["Original", "16:9", "4:3", "2.35:1"], s.Aspect, v => s.Aspect = v)]));
        Tab("Audio", "M2 8H7L14 2V22L7 16H2ZM17 7H19V17H17Z", () => (
            [Head("Configuración general"), Pick("Altavoces:", ["Automático", "Estéreo", "5.1", "7.1"], s.Channels, v => s.Channels = v), Check("Enviar audio original por HDMI o S/PDIF", s.Bitstream, v => s.Bitstream = v)],
            [Head("Sincronización de labios"), Delay("Sincronización de labios", s.AudioDelay, v => s.AudioDelay = v)]));
        Tab("Subtítulos", "M2 3H22V16H17V21L11 16H2Z", () => (
            [Head("Opciones de subtítulos"), Pick("Fuente:", ["Agency FB", .. Fx.Fonts.Where(x => !x.Contains("WinUI")), "Segoe UI", "Bahnschrift", "Arial", "Verdana"], s.SubFont, v => s.SubFont = v), Pick("Tamaño de fuente:", ["Pequeño", "Normal", "Grande"], s.SubSize, v => s.SubSize = v),
             Pick("Color de fuente:", ["Amarillo", "Blanco", "Celeste"], s.SubColor, v => s.SubColor = v), Pick("Codificación:", ["Automática", "UTF-8", "Europa occidental"], s.SubCodepage, v => s.SubCodepage = v),
             Check("Cargar subtítulos del mismo nombre", s.SubAuto, v => s.SubAuto = v)],
            [Head("Sincronización de los subtítulos"), Delay("Sincronización de los subtítulos", s.SubDelay, v => s.SubDelay = v)]));
        Put(new Border { Margin = new(10, 0, 10, 0), Background = B("#26000000"), Child = strip }, 1);
        Put(body, 2);

        var foot = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center, Margin = new(0, 0, 10, 0) };
        Button F(string t, Action a) { var b = new Button { Content = t, Margin = new(2, 0, 0, 0), Style = (Style)FindResource("FlatButton") }; b.Click += (_, _) => a(); foot.Children.Add(b); return b; }
        F("Aceptar", () => DialogResult = true);
        F("Cancelar", Close);
        Put(foot, 3);
        Content = root;
        tabs[0].RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
    }

    void Fill((UIElement[] left, UIElement[] right) page)
    {
        body.Children.Clear(); body.ColumnDefinitions.Clear();
        int i = 0;
        foreach (var col in new[] { page.left, page.right })
        {
            body.ColumnDefinitions.Add(new());
            var p = new StackPanel { Margin = new(10, 5, 10, 0) };
            foreach (var e in col) p.Children.Add(e);
            Grid.SetColumn(p, i++);
            body.Children.Add(p);
        }
    }

    void Set(Action a) { a(); changed(s); }

    static UIElement Head(string t) => new Border { BorderBrush = B("#24FFFFFF"), BorderThickness = new(0, 0, 0, 1), Padding = new(10, 6, 0, 5), Margin = new(0, 0, 0, 6), Child = new TextBlock { Text = t, Foreground = B("#FF4F7B") } };

    UIElement Check(string t, bool on, Action<bool> set)
    {
        var c = new CheckBox { Content = t, IsChecked = on, Margin = new(10, 0, 0, 0) };
        c.Checked += (_, _) => Set(() => set(true));
        c.Unchecked += (_, _) => Set(() => set(false));
        return c;
    }

    static DockPanel Row(string t, FrameworkElement e)
    {
        var d = new DockPanel { Height = 34, Margin = new(10, 0, 0, 0), LastChildFill = false };
        AutomationProperties.SetName(e, t.TrimEnd(':'));
        d.Children.Add(new TextBlock { Text = t, VerticalAlignment = VerticalAlignment.Center });
        DockPanel.SetDock(e, Dock.Right);
        d.Children.Add(e);
        return d;
    }

    UIElement Pick(string t, string[] options, string value, Action<string> set)
    {
        var c = new ComboBox { ItemsSource = options, SelectedItem = value, Width = 190 };
        c.SelectionChanged += (_, _) => { if (c.SelectedItem is string v) Set(() => set(v)); };
        return Row(t, c);
    }

    UIElement Delay(string name, int value, Action<int> set)
    {
        var text = new TextBlock { Text = value + " ms", Width = 66, TextAlignment = TextAlignment.Right, Foreground = B("#FF4F7B"), VerticalAlignment = VerticalAlignment.Center };
        var bar = new Bar { Maximum = 4000, Value = value + 2000 };
        AutomationProperties.SetName(bar, name);
        void To(int ms) { text.Text = ms + " ms"; Set(() => set(ms)); }
        bar.Picked += (v, _) => To((int)Math.Round((v - 2000) / 50) * 50);
        var zero = new Button { Content = "Restablecer", Margin = new(10, 8, 0, 0), HorizontalAlignment = HorizontalAlignment.Left, Style = (Style)FindResource("FlatButton") };
        zero.Click += (_, _) => { bar.Value = 2000; To(0); };
        var d = new DockPanel { Height = 34, Margin = new(10, 0, 10, 0) };
        DockPanel.SetDock(text, Dock.Right);
        d.Children.Add(text); d.Children.Add(bar);
        return new StackPanel { Children = { d, zero } };
    }

    UIElement Folder()
    {
        var b = new Button { Content = new TextBlock { Text = s.CaptureFolder, TextTrimming = TextTrimming.CharacterEllipsis, MaxWidth = 340 }, Width = 370, Background = B("#1FFFFFFF"), Margin = new(10, 0, 0, 0), HorizontalAlignment = HorizontalAlignment.Left, Style = (Style)FindResource("FlatButton") };
        AutomationProperties.SetName(b, "Carpeta de capturas");
        b.Click += (_, _) =>
        {
            var d = new Microsoft.Win32.OpenFolderDialog { Title = "Carpeta de capturas", InitialDirectory = s.CaptureFolder };
            if (d.ShowDialog(this) != true) return;
            ((TextBlock)b.Content).Text = d.FolderName;
            Set(() => s.CaptureFolder = d.FolderName);
        };
        return b;
    }
}
