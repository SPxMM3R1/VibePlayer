using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Runtime.InteropServices;

namespace VibePlayer;

public class IconButton : Button
{
    static DependencyProperty P<T>(string n, T d) => DependencyProperty.Register(n, typeof(T), typeof(IconButton), new PropertyMetadata(d));
    public static readonly DependencyProperty DataProperty = P<Geometry?>("Data", null);
    public static readonly DependencyProperty OutlineProperty = P("Outline", false);
    public static readonly DependencyProperty BoxProperty = P("Box", 22.0);
    public static readonly DependencyProperty IconSizeProperty = P("IconSize", 20.0);
    public Geometry? Data { get => (Geometry?)GetValue(DataProperty); set => SetValue(DataProperty, value); }
    public bool Outline { get => (bool)GetValue(OutlineProperty); set => SetValue(OutlineProperty, value); }
    /// <summary>Lado del cuadro en el que está dibujado el icono.</summary>
    public double Box { get => (double)GetValue(BoxProperty); set => SetValue(BoxProperty, value); }
    public double IconSize { get => (double)GetValue(IconSizeProperty); set => SetValue(IconSizeProperty, value); }
}

/// <summary>Barra fina de avance o volumen, sin tirador visible salvo al pasar el cursor.</summary>
public class Bar : FrameworkElement
{
    static readonly Brush Track = Frozen("#05080B"), Fill = Frozen("#F4386B");
    static Brush Frozen(string c) { var b = new SolidColorBrush((Color)ColorConverter.ConvertFromString(c)); b.Freeze(); return b; }
    double value, max = 1;
    public bool Dragging { get; private set; }
    /// <summary>Valor elegido por el usuario; el segundo dato indica si aún está arrastrando.</summary>
    public event Action<double, bool>? Picked;
    public event Action<double?>? Hovered;

    public double Maximum { get => max; set { max = value > 0 ? value : 1; InvalidateVisual(); } }
    public double Value { get => value; set { if (Dragging) return; this.value = value; InvalidateVisual(); } }

    protected override void OnRender(DrawingContext d)
    {
        double w = ActualWidth, y = ActualHeight / 2, x = Math.Clamp(value / max, 0, 1) * w;
        d.DrawRectangle(Brushes.Transparent, null, new Rect(RenderSize));
        d.DrawRectangle(Track, null, new Rect(0, y - 1.5, w, 3));
        d.DrawRectangle(Fill, null, new Rect(0, y - 1.5, x, 3));
        if (IsMouseOver || Dragging) d.DrawEllipse(Brushes.White, null, new Point(x, y), 5.5, 5.5);
    }

    double At(MouseEventArgs e) => Math.Clamp(e.GetPosition(this).X / Math.Max(1, ActualWidth), 0, 1) * max;
    void Pick(MouseEventArgs e, bool dragging) { value = At(e); InvalidateVisual(); Picked?.Invoke(value, dragging); }
    protected override void OnMouseLeftButtonDown(MouseButtonEventArgs e) { Dragging = CaptureMouse(); Pick(e, true); e.Handled = true; }
    protected override void OnMouseMove(MouseEventArgs e) { Hovered?.Invoke(At(e)); if (Dragging) Pick(e, true); }
    protected override void OnMouseLeftButtonUp(MouseButtonEventArgs e) { if (!Dragging) return; Pick(e, false); ReleaseMouseCapture(); e.Handled = true; }
    protected override void OnLostMouseCapture(MouseEventArgs e) { Dragging = false; InvalidateVisual(); }
    protected override void OnMouseEnter(MouseEventArgs e) => InvalidateVisual();
    protected override void OnMouseLeave(MouseEventArgs e) { Hovered?.Invoke(null); InvalidateVisual(); }
}

/// <summary>Fondo en abanico que se ve cuando no hay video.</summary>
public class IdleArt : FrameworkElement
{
    protected override void OnRender(DrawingContext d)
    {
        double w = ActualWidth, h = ActualHeight, r = Math.Max(w, h) * 1.2;
        var c = new Point(w / 2, h * .45);
        d.PushClip(new RectangleGeometry(new Rect(RenderSize)));
        d.DrawRectangle(new SolidColorBrush(Color.FromRgb(13, 42, 69)), null, new Rect(RenderSize));
        Point At(double a, double k) => new(c.X + r * k * Math.Cos(a), c.Y + r * k * Math.Sin(a));
        const int n = 40;
        for (int i = 0; i < n; i++)
        {
            double a = 2 * Math.PI * i / n, s = 2 * Math.PI / n * 1.35;
            double t = Math.Clamp((Math.Cos(a + .5) + 1) / 2 * 1.45 - .18, 0, 1);
            t = Math.Clamp(t + (i % 2 == 1 ? .07 : -.05), 0, 1);
            byte M(int x, int y) => (byte)(x + (y - x) * t);
            var g = new StreamGeometry();
            using (var x = g.Open())
            {
                x.BeginFigure(c, true, true);
                x.QuadraticBezierTo(At(a - .75, .33), At(a, 1), false, false);
                x.LineTo(At(a + s, 1), false, false);
                x.QuadraticBezierTo(At(a + s - .75, .33), c, false, false);
            }
            d.DrawGeometry(new SolidColorBrush(Color.FromRgb(M(13, 234), M(42, 44), M(69, 92))), null, g);
        }
        Color S(byte a) => Color.FromArgb(a, 13, 34, 56);
        d.DrawEllipse(new RadialGradientBrush(new GradientStopCollection { new(S(242), .25), new(S(0), 1) }), null, c, h * .5, h * .5);
        d.Pop();
    }
}

/// <summary>Ventana nativa donde dibuja libmpv.</summary>
public class VideoHost : HwndHost
{
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateWindowEx(int ex, string cls, string name, int style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr inst, IntPtr p);
    [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr h);
    public event Action<IntPtr>? Ready;
    protected override HandleRef BuildWindowCore(HandleRef parent)
    {
        const int child = 0x40000000, visible = 0x10000000, clip = 0x02000000 | 0x04000000, blackRect = 0x4;
        var h = CreateWindowEx(0, "static", "", child | visible | clip | blackRect, 0, 0, 10, 10, parent.Handle, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
        if (h == IntPtr.Zero) throw new InvalidOperationException("No se pudo crear la superficie de video.");
        Ready?.Invoke(h);
        return new HandleRef(this, h);
    }
    protected override void DestroyWindowCore(HandleRef h) => DestroyWindow(h.Handle);
}
