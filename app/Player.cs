using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Threading;

namespace VibePlayer;

public record Track(string Type, string Id, string Label, bool Selected);

/// <summary>Estado y órdenes de reproducción. Todos los eventos llegan en el hilo de la interfaz.</summary>
public sealed class Player : IDisposable
{
    public static readonly string[] Extensions =
        ".mkv .mp4 .m4v .avi .mov .wmv .webm .ts .m2ts .mts .mpg .mpeg .flv .ogv .vob .3gp .divx .mp3 .flac .m4a .ogg .opus .wav".Split(' ');
    static readonly string[] SubExtensions = [".srt", ".ass", ".ssa", ".sub", ".vtt", ".sup"];

    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode)] static extern int StrCmpLogicalW(string a, string b);

    readonly Mpv mpv = new();
    readonly Dispatcher ui;
    bool initialized;

    public Settings Settings { get; set; }
    public List<string> Items { get; } = [];
    public int Index { get; private set; } = -1;
    public bool Loaded { get; private set; }
    public bool Paused { get; private set; }
    public bool Ended { get; private set; }
    public bool Loop { get; private set; }
    public bool Muted { get; private set; }
    public bool SubsVisible { get; private set; } = true;
    public double Time { get; private set; }
    public double Duration { get; private set; }
    public double Volume { get; private set; }
    public string? Current => Index >= 0 && Index < Items.Count ? Items[Index] : null;

    public event Action? Changed, ListChanged, Opened;
    /// <summary>Aviso breve en pantalla: play, pause, shot o un texto.</summary>
    public event Action<string>? Notice;

    public Player(Settings settings, Dispatcher dispatcher) { Settings = settings; ui = dispatcher; Volume = settings.Volume; }

    public void Attach(IntPtr window)
    {
        string later = Path.Combine(Settings.Folder, "posiciones");
        foreach (var (k, v) in new (string, string)[] {
            ("wid", window.ToInt64().ToString()), ("config", "no"), ("terminal", "no"), ("idle", "yes"), ("force-window", "no"),
            ("osc", "no"), ("osd-level", "0"), ("input-default-bindings", "no"), ("input-vo-keyboard", "no"), ("input-cursor", "no"),
            ("vo", "gpu-next"), ("gpu-api", "d3d11"), ("keep-open", "yes"), ("deband", "yes"), ("ytdl", "no"), ("sub-fonts-dir", Fx.FontFolder),
            ("sub-margin-y", "14"), ("sub-border-size", "2"), ("sub-shadow-offset", "1"),
            ("watch-later-dir", later), ("watch-later-options", "start"), ("volume", ((int)Volume).ToString()) })
            mpv.Option(k, v);
        mpv.PropertyChanged += (n, v) => ui.BeginInvoke(() => OnProperty(n, v));
        mpv.FileLoaded += () => ui.BeginInvoke(() =>
        {
            Loaded = true; Ended = false;
            mpv.Set("pause", false);
            Changed?.Invoke(); Opened?.Invoke();
        });
        mpv.FileFailed += e => ui.BeginInvoke(() => { Loaded = false; Changed?.Invoke(); Notice?.Invoke("No se pudo abrir el archivo"); });
        mpv.Initialize();
        initialized = true;
        mpv.Observe("time-pos", "duration", "pause", "volume", "mute", "eof-reached", "sub-visibility", "loop-file");
        Apply();
    }

    void OnProperty(string name, string? v)
    {
        switch (name)
        {
            case "time-pos": Time = Mpv.Number(v); break;
            case "duration": Duration = Mpv.Number(v); break;
            case "pause": Paused = v == "yes"; break;
            case "volume": Volume = Mpv.Number(v); break;
            case "mute": Muted = v == "yes"; break;
            case "sub-visibility": SubsVisible = v == "yes"; break;
            case "loop-file": Loop = v is not (null or "no" or "0"); break;
            case "eof-reached":
                bool ended = v == "yes";
                if (ended && !Ended && Settings.AutoNext && Index + 1 < Items.Count) { Ended = false; Go(Index + 1); return; }
                Ended = ended;
                break;
        }
        Changed?.Invoke();
    }

    /// <summary>Aplica los ajustes al motor. Se puede llamar en cualquier momento.</summary>
    public void Apply()
    {
        if (!initialized) return;
        var s = Settings;
        mpv.Set("hwdec", s.Hardware ? "auto-safe" : "no");
        mpv.Set("deinterlace", s.Deinterlace == "Auto" ? "auto" : "no");
        mpv.Set("video-aspect-override", s.Aspect == "Original" ? "no" : s.Aspect);
        mpv.Set("hr-seek", s.ExactSeek ? "yes" : "default");
        mpv.Set("resume-playback", s.Resume);
        mpv.Set("audio-channels", s.Channels switch { "Estéreo" => "stereo", "5.1" => "5.1", "7.1" => "7.1", _ => "auto-safe" });
        mpv.Set("audio-spdif", s.Bitstream ? "ac3,eac3,dts-hd,truehd" : "");
        mpv.Set("audio-delay", s.AudioDelay / 1000.0);
        mpv.Set("sub-font", s.SubFont);
        mpv.Set("sub-font-size", s.SubSize switch { "Pequeño" => 38, "Grande" => 62, _ => 50 });
        mpv.Set("sub-color", s.SubColor switch { "Blanco" => "#FFFFFF", "Celeste" => "#8FE3FF", _ => "#FFEE1F" });
        mpv.Set("sub-codepage", s.SubCodepage switch { "UTF-8" => "utf-8", "Europa occidental" => "cp1252", _ => "auto" });
        mpv.Set("sub-auto", s.SubAuto ? "fuzzy" : "no");
        mpv.Set("sub-delay", s.SubDelay / 1000.0);
        mpv.Set("video-sync", s.Smooth ? "display-resample" : "audio");
        mpv.Set("tscale", "oversample");
        mpv.Set("interpolation", s.Smooth);
        mpv.Set("glsl-shaders", s.Detail ? Path.Combine(AppContext.BaseDirectory, "shaders", "detalle.glsl").Replace('\\', '/') : "");
        mpv.Set("gamma", s.Light ? 8 : 0);
        mpv.Set("contrast", s.Light ? 4 : 0);
        mpv.Set("af", s.AudioBoost && !s.Bitstream ? "lavfi=[dynaudnorm=f=250:g=15:m=6]" : "");
    }

    /// <summary>Abre archivos o una dirección. Con un solo archivo, la lista toma los videos de su carpeta.</summary>
    public void Open(IReadOnlyList<string> paths)
    {
        var subs = paths.Where(p => SubExtensions.Contains(Path.GetExtension(p).ToLowerInvariant())).ToList();
        var media = paths.Except(subs).SelectMany(p => Directory.Exists(p) ? InFolder(p) : [p]).ToList();
        if (media.Count == 0)
        {
            if (Loaded) foreach (var s in subs) AddSubtitle(s);
            return;
        }
        Items.Clear();
        int start = 0;
        if (media.Count == 1 && File.Exists(media[0]))
        {
            string file = Path.GetFullPath(media[0]);
            Items.AddRange(InFolder(Path.GetDirectoryName(file)!));
            start = Items.FindIndex(x => x.Equals(file, StringComparison.OrdinalIgnoreCase));
            if (start < 0) { Items.Insert(0, file); start = 0; }
        }
        else Items.AddRange(media);
        Go(start);
    }

    static List<string> InFolder(string folder)
    {
        try
        {
            var l = Directory.EnumerateFiles(folder).Where(f => Extensions.Contains(Path.GetExtension(f).ToLowerInvariant())).ToList();
            l.Sort(StrCmpLogicalW);
            return l;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return []; }
    }

    public void Add(IEnumerable<string> files) { Items.AddRange(files); ListChanged?.Invoke(); if (!Loaded && Items.Count > 0) Go(Math.Max(Index, 0)); }

    void Remember() { if (Settings.Resume && Loaded && !Ended) mpv.Command("write-watch-later-config"); }

    public void Go(int i)
    {
        if (i < 0 || i >= Items.Count) return;
        Remember();
        Index = i; Time = 0; Duration = 0;
        mpv.Set("video-rotate", "0");
        mpv.Command("loadfile", Items[i]);
        ListChanged?.Invoke(); Changed?.Invoke();
    }
    public void Next() => Go(Index + 1);
    public void Previous() => Go(Index - 1);

    public void Toggle()
    {
        if (!Loaded) { if (Items.Count > 0) Go(Math.Max(Index, 0)); return; }
        if (Ended) { mpv.Command("seek", "0", "absolute"); mpv.Set("pause", false); Notice?.Invoke("play"); return; }
        mpv.Set("pause", !Paused);
        Notice?.Invoke(Paused ? "play" : "pause");
    }

    public void Stop()
    {
        Remember();
        mpv.Command("stop");
        Loaded = false; Ended = false; Time = 0; Duration = 0;
        Changed?.Invoke();
    }

    public void Seek(double seconds) { if (Loaded) mpv.Command("seek", seconds.ToString(System.Globalization.CultureInfo.InvariantCulture)); }
    public void SeekTo(double seconds, bool fast) { if (Loaded) mpv.Command("seek", seconds.ToString("0.###", System.Globalization.CultureInfo.InvariantCulture), fast ? "absolute+keyframes" : "absolute+exact"); }
    public void Frame() { if (Loaded) mpv.Command("frame-step"); }
    public void SetVolume(double v) { v = Math.Clamp(v, 0, 100); mpv.Set("volume", v); if (Muted && v > 0) mpv.Set("mute", false); }
    public void ToggleMute() => mpv.Set("mute", !Muted);
    public void ToggleLoop() => mpv.Set("loop-file", Loop ? "no" : "inf");
    public void ToggleSubs() => mpv.Set("sub-visibility", !SubsVisible);
    public void Rotate() { if (Loaded) mpv.Set("video-rotate", (Mpv.Number(mpv.Get("video-rotate")) + 90) % 360); }
    public void AddSubtitle(string file) => mpv.Command("sub-add", file, "select");

    public void Capture()
    {
        if (!Loaded) return;
        string file = Path.Combine(Settings.CaptureFolder, $"VibePlayer {DateTime.Now:yyyy-MM-dd HH.mm.ss.fff}.png");
        Notice?.Invoke(Directory.Exists(Settings.CaptureFolder) && mpv.Command("screenshot-to-file", file, "subtitles") >= 0 ? "shot" : "No se pudo guardar la captura");
    }

    public List<Track> Tracks()
    {
        var l = new List<Track>();
        int n = (int)Mpv.Number(mpv.Get("track-list/count"));
        for (int i = 0; i < n; i++)
        {
            string? P(string k) => mpv.Get($"track-list/{i}/{k}");
            string id = P("id") ?? "", label = string.Join(" · ", new[] { P("lang"), P("title"), P("codec") }.Where(x => !string.IsNullOrEmpty(x)));
            l.Add(new(P("type") ?? "", id, $"{id}. {label}", P("selected") == "yes"));
        }
        return l;
    }
    public void Select(string type, string id) => mpv.Set(type switch { "audio" => "aid", "sub" => "sid", _ => "vid" }, id);

    public List<string> Chapters()
    {
        int n = (int)Mpv.Number(mpv.Get("chapter-list/count"));
        return Enumerable.Range(0, n).Select(i => mpv.Get($"chapter-list/{i}/title") is { Length: > 0 } t ? t : $"Capítulo {i + 1}").ToList();
    }
    public void Chapter(int i) => mpv.Set("chapter", i);

    public string Details()
    {
        string G(string k, string none = "—") => mpv.Get(k) is { Length: > 0 } v ? v : none;
        string hw = G("hwdec-current", "no");
        return $"Video: {G("video-format")}, {G("width")} × {G("height")}, {Mpv.Number(mpv.Get("container-fps")):0.###} fps\n" +
               $"Audio: {G("audio-codec-name")}, {G("audio-params/channel-count")} canales\n" +
               $"Decodificación: {(hw == "no" ? "procesador" : "GPU (" + hw + ")")}\n" +
               $"Fotogramas perdidos: {G("frame-drop-count", "0")}";
    }

    public void Dispose()
    {
        if (!initialized) return;
        initialized = false;
        Remember();
        Settings.Volume = Volume;
        Settings.Save();
        mpv.Dispose();
    }
}
