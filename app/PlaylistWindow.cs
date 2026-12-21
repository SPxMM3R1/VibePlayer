using System.IO;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Data;
using System.Windows.Input;
using System.Windows.Markup;
using System.Windows.Media;

namespace VibePlayer;

/// <summary>Lista de reproducción en una ventana aparte, sin miniaturas.</summary>
public class PlaylistWindow : Window
{
    readonly Player player;
    readonly ListBox box = new() { Background = Brushes.Transparent, BorderThickness = new Thickness(0), FocusVisualStyle = null };

    public PlaylistWindow(Player player)
    {
        this.player = player;
        Title = "Lista de reproducción"; Width = 360; Height = 480; MinWidth = 260; MinHeight = 200;
        WindowStyle = WindowStyle.None; ShowInTaskbar = false; ShowActivated = false; AllowDrop = true; UseLayoutRounding = true;
        Fx.UseMica(this); Foreground = (Brush)FindResource("Ink");
        System.Windows.Shell.WindowChrome.SetWindowChrome(this, new() { CaptionHeight = 34, ResizeBorderThickness = new(6), GlassFrameThickness = new(-1), UseAeroCaptionButtons = false });

        var head = new DockPanel { Height = 34, Background = Brushes.Transparent };
        IconButton Button(string name, string shape, Action run)
        {
            var b = new IconButton { Data = Geometry.Parse(shape), Outline = true, Width = 40, Height = 34, IconSize = 12, ToolTip = name };
            AutomationProperties.SetName(b, name);
            System.Windows.Shell.WindowChrome.SetIsHitTestVisibleInChrome(b, true);
            b.Click += (_, _) => run();
            DockPanel.SetDock(b, Dock.Right);
            head.Children.Add(b);
            return b;
        }
        Button("Cerrar lista", "M4 4L18 18M18 4L4 18", Close);
        Button("Agregar a la lista", "M11 3V19M3 11H19", AddFiles);
        head.Children.Add(new TextBlock { Text = "Lista de reproducción", FontSize = 12, Margin = new(15, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center });

        box.ItemContainerStyle = (Style)XamlReader.Parse("""
            <Style xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml" TargetType="ListBoxItem">
              <Setter Property="Template"><Setter.Value><ControlTemplate TargetType="ListBoxItem">
                <Border x:Name="B" Background="Transparent" Padding="15,10"><ContentPresenter/></Border>
                <ControlTemplate.Triggers>
                  <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="B" Property="Background" Value="#14FFFFFF"/></Trigger>
                  <Trigger Property="IsSelected" Value="True"><Setter TargetName="B" Property="Background" Value="#26FFFFFF"/></Trigger>
                </ControlTemplate.Triggers></ControlTemplate></Setter.Value></Setter>
            </Style>
            """);
        ScrollViewer.SetHorizontalScrollBarVisibility(box, ScrollBarVisibility.Disabled);
        box.MouseDoubleClick += (_, _) => { if (box.SelectedIndex >= 0) player.Go(box.SelectedIndex); };
        var root = new DockPanel();
        DockPanel.SetDock(head, Dock.Top);
        root.Children.Add(head); root.Children.Add(box);
        Content = root;

        Drop += (_, e) => { if (e.Data.GetData(DataFormats.FileDrop) is string[] f) player.Add(f.Where(x => Player.Extensions.Contains(Path.GetExtension(x).ToLowerInvariant()))); };
        player.ListChanged += Fill;
        Closed += (_, _) => player.ListChanged -= Fill;
        Fill();
    }

    void Fill()
    {
        var accent = (Brush)FindResource("Accent");
        box.Items.Clear();
        for (int i = 0; i < player.Items.Count; i++)
        {
            var t = new TextBlock { Text = Path.GetFileName(player.Items[i]) is { Length: > 0 } n ? n : player.Items[i], TextTrimming = TextTrimming.CharacterEllipsis, ToolTip = player.Items[i], FontSize = 13 };
            t.Foreground = i == player.Index ? accent : (Brush)FindResource("Ink");
            box.Items.Add(t);
        }
        if (player.Index >= 0 && player.Index < box.Items.Count) { box.SelectedIndex = player.Index; box.ScrollIntoView(box.SelectedItem); }
    }

    void AddFiles()
    {
        var d = new Microsoft.Win32.OpenFileDialog { Multiselect = true, Title = "Agregar a la lista", Filter = "Video y audio|" + string.Join(";", Player.Extensions.Select(x => "*" + x)) };
        if (d.ShowDialog(this) == true) player.Add(d.FileNames);
    }
}
