using System.Windows;

namespace VibePlayer;

public partial class App : Application
{
    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        Fx.UseFont(Fx.DefaultFont);
        try { new MainWindow(e.Args).Show(); }
        catch (Exception x) when (x is DllNotFoundException or InvalidOperationException)
        {
            MessageBox.Show("VibePlayer no pudo iniciar el motor de video.\n\n" + x.Message, "VibePlayer", MessageBoxButton.OK, MessageBoxImage.Error);
            Shutdown(1);
        }
    }
}
