using System.IO;
using System.Text.Json;

namespace VibePlayer;

public sealed class Settings
{
    // General
    public string UiFont { get; set; } = Fx.DefaultFont;
    public bool OnTop { get; set; }
    public bool AppFullscreen { get; set; }
    public bool AutoNext { get; set; }
    public bool Resume { get; set; }
    public bool PlayFullscreen { get; set; }
    public bool ExactSeek { get; set; }
    public string Step { get; set; } = "10 s";
    public string CaptureFolder { get; set; } = Environment.GetFolderPath(Environment.SpecialFolder.MyPictures);
    // Vídeo
    public bool Hardware { get; set; } = true;
    public string Deinterlace { get; set; } = "Auto";
    public string Aspect { get; set; } = "Original";
    // Audio
    public string Channels { get; set; } = "Automático";
    public bool Bitstream { get; set; }
    public int AudioDelay { get; set; }
    // Subtítulos
    public string SubFont { get; set; } = "Agency FB";
    public string SubSize { get; set; } = "Normal";
    public string SubColor { get; set; } = "Amarillo";
    public string SubCodepage { get; set; } = "Automática";
    public bool SubAuto { get; set; } = true;
    public int SubDelay { get; set; }
    // Mejoras
    public bool Smooth { get; set; }
    public bool Detail { get; set; }
    public bool Light { get; set; }
    public bool AudioBoost { get; set; }
    // Estado
    public double Volume { get; set; } = 70;

    public int StepSeconds => int.TryParse(Step.Split(' ')[0], out var n) ? n : 10;

    /// <summary>VIBEPLAYER_DATA permite usar otra carpeta de datos, por ejemplo en pruebas.</summary>
    public static string Folder { get; } = Environment.GetEnvironmentVariable("VIBEPLAYER_DATA") is { Length: > 0 } f
        ? f : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "VibePlayer");
    static string FilePath => Path.Combine(Folder, "settings.json");

    public Settings Clone() => (Settings)MemberwiseClone();

    public static Settings Load()
    {
        try { return JsonSerializer.Deserialize<Settings>(File.ReadAllText(FilePath)) ?? new(); }
        catch (Exception e) when (e is IOException or JsonException or UnauthorizedAccessException) { return new(); }
    }

    public void Save()
    {
        try
        {
            Directory.CreateDirectory(Folder);
            File.WriteAllText(FilePath, JsonSerializer.Serialize(this, new JsonSerializerOptions { WriteIndented = true }));
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
    }
}
