using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Screenstop.App.Editor;
using Screenstop.App.Library;
using Screenstop.App.Pin;
using Screenstop.App.Theming;
using Screenstop.Core.History;
using Screenstop.App.Capture;
using Screenstop.App.Diagnostics;
using Screenstop.App.Hotkeys;
using Screenstop.App.Infrastructure;
using Screenstop.App.Preview;
using Screenstop.App.Settings;
using Screenstop.App.Tray;
using Screenstop.Core.Diagnostics;
using Screenstop.Core.Settings;

namespace Screenstop.App;

public partial class App : Application
{
    private const string SingleInstanceMutexName = @"Local\Screenstop.SingleInstance";
    private const string SingleInstanceEventName = @"Local\Screenstop.ShowSettings";

    private Mutex? _mutex;
    private EventWaitHandle? _showSettingsSignal;
    private TrayController? _tray;
    private HotkeyService? _hotkeys;
    private CaptureCoordinator? _coordinator;
    private PreviewPanelPresenter? _preview;

    protected override void OnStartup(StartupEventArgs e)
    {
        DispatcherUnhandledException += OnDispatcherUnhandledException;
        AppDomain.CurrentDomain.UnhandledException += (_, args) =>
        {
            TraceLog.Write($"unhandled appdomain exception: {args.ExceptionObject}");
            WriteCrashReport(args.ExceptionObject as Exception, args.IsTerminating);
        };
        TaskScheduler.UnobservedTaskException += (_, args) =>
        {
            TraceLog.Write($"unobserved task exception: {args.Exception}");
            WriteCrashReport(args.Exception, isTerminating: false);
            args.SetObserved();
        };

        int selfTest = Array.IndexOf(e.Args, "--self-test");
        if (selfTest >= 0)
        {
            base.OnStartup(e);
            string directory = selfTest + 1 < e.Args.Length ? e.Args[selfTest + 1] : "self-test";
            Shutdown(UiSnapshot.Run(Path.GetFullPath(directory)));
            return;
        }

        _mutex = new Mutex(initiallyOwned: true, SingleInstanceMutexName, out var createdNew);
        if (!createdNew)
        {
            // Mac parity: relaunching surfaces Settings when the tray icon is
            // hidden (the only way back into the app in that state).
            try
            {
                if (EventWaitHandle.TryOpenExisting(SingleInstanceEventName, out var signal))
                {
                    signal.Set();
                    signal.Dispose();
                }
            }
            catch (Exception)
            {
            }

            Shutdown(0);
            return;
        }

        _showSettingsSignal = new EventWaitHandle(false, EventResetMode.AutoReset, SingleInstanceEventName);
        _ = Task.Run(WaitForShowSettingsSignal);

        base.OnStartup(e);

        var initialSettings = SettingsStore.Load();
        Theme.Apply(initialSettings.Appearance);

        _tray = new TrayController();
        _tray.Initialize(new TrayController.TrayActions(
            OpenSettings: OpenSettings,
            CaptureFullscreen: () => _coordinator?.HandleHotkey(null, CaptureMode.Fullscreen),
            CaptureWindow: () => _coordinator?.HandleHotkey(null, CaptureMode.Window),
            CaptureArea: () => _coordinator?.HandleHotkey(null, CaptureMode.Area),
            CaptureText: () => _coordinator?.HandleHotkey(null, CaptureMode.Text),
            OpenLibrary: OpenLibrary,
            OpenImage: OpenImage,
            EditClipboard: EditClipboard,
            PinClipboard: PinClipboard,
            OpenScreenshotsFolder: OpenScreenshotsFolder));
        _tray.SetVisible(initialSettings.ShowTrayIcon);

        // The capture preview card is the only surface that reports back; the
        // app raises no toasts or shell notifications of its own.
        _preview = new PreviewPanelPresenter();
        _coordinator = new CaptureCoordinator(DiscardNotification, OnCaptureCompleted);
        _hotkeys = HotkeyService.Start(out var conflicts);
        _hotkeys.HotkeyPressed += _coordinator.HandleHotkey;

        if (conflicts.Count > 0)
        {
            string combos = string.Join(", ", conflicts.Select(HotkeyService.Describe));
            DiscardNotification("Hotkey conflict", $"{combos} could not be registered and are ignored.");
        }
    }

    /// <summary>
    /// Notification sink. The preview card communicates every outcome the user
    /// needs, so nothing is announced separately.
    /// </summary>
    private static void DiscardNotification(string title, string message, string? thumbnailPath = null)
    {
    }

    private void OnCaptureCompleted(AfterCaptureResult result, string captureType)
    {
        _preview?.OnCapture(result, captureType);

        var settings = SettingsStore.Load();
        if (settings.AfterCaptureAnnotate)
        {
            _preview?.OpenEditor(result);
        }
    }

    private LibraryWindow? _libraryWindow;

    private void OpenLibrary()
    {
        if (_libraryWindow is { IsLoaded: true })
        {
            _libraryWindow.Reload();
            _libraryWindow.Activate();
            return;
        }

        _libraryWindow = new LibraryWindow();
        _libraryWindow.Closed += (_, _) => _libraryWindow = null;
        _libraryWindow.Show();
        _libraryWindow.Activate();
    }

    private static void OpenImage()
    {
        var dialog = new Microsoft.Win32.OpenFileDialog
        {
            Title = "Open in Markup",
            Filter = "Images|*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif",
        };
        if (dialog.ShowDialog() == true)
        {
            new AnnotationEditorWindow(dialog.FileName).Show();
        }
    }

    /// Stages the clipboard picture as a file and opens it in the editor.
    private static void EditClipboard()
    {
        try
        {
            if (Clipboard.GetImage() is not { } image)
            {
                return;
            }

            string directory = Path.Combine(Path.GetTempPath(), "Screenstop");
            Directory.CreateDirectory(directory);
            string path = FileNaming.ResolveUnique(directory, $"Clipboard_{DateTime.Now:yyyyMMdd_HHmmss}.png");

            // Clipboard bitmaps often carry a zeroed alpha channel; drop it.
            var opaque = new FormatConvertedBitmap(image, PixelFormats.Bgr32, null, 0);
            var encoder = new PngBitmapEncoder();
            encoder.Frames.Add(BitmapFrame.Create(opaque));
            using (var stream = File.Create(path))
            {
                encoder.Save(stream);
            }

            new AnnotationEditorWindow(path).Show();
        }
        catch (Exception ex)
        {
            TraceLog.Write($"could not mark up clipboard: {ex.Message}");
            Hud.Show("Clipboard Unavailable", ex.Message);
        }
    }

    private static void PinClipboard()
    {
        try
        {
            if (Clipboard.GetImage() is { } image)
            {
                var opaque = new FormatConvertedBitmap(image, PixelFormats.Bgr32, null, 0);
                opaque.Freeze();
                PinWindow.Show(opaque);
            }
        }
        catch (Exception ex)
        {
            TraceLog.Write($"could not pin clipboard: {ex.Message}");
            Hud.Show("Clipboard Unavailable", ex.Message);
        }
    }

    private static void OpenScreenshotsFolder()
    {
        try
        {
            var settings = SettingsStore.Load();
            string directory = string.IsNullOrWhiteSpace(settings.ExportDirectoryPath)
                ? SettingsStore.DefaultExportDirectoryPath
                : settings.ExportDirectoryPath;
            Directory.CreateDirectory(directory);
            Process.Start(new ProcessStartInfo("explorer.exe", $"\"{directory}\"") { UseShellExecute = true });
        }
        catch (Exception ex)
        {
            TraceLog.Write($"could not open screenshots folder: {ex.Message}");
        }
    }

    private void WaitForShowSettingsSignal()
    {
        while (_showSettingsSignal is not null && _showSettingsSignal.WaitOne())
        {
            Dispatcher.BeginInvoke(() =>
            {
                if (!SettingsStore.Load().ShowTrayIcon)
                {
                    OpenSettings();
                }
            });
        }
    }

    protected override void OnExit(ExitEventArgs e)
    {
        if (_hotkeys is not null)
        {
            if (_coordinator is not null)
            {
                _hotkeys.HotkeyPressed -= _coordinator.HandleHotkey;
            }

            _hotkeys.Dispose();
            _hotkeys = null;
        }

        _coordinator = null;

        PinWindow.CloseAll();
        Theme.Shutdown();

        _preview?.Shutdown();
        _preview = null;

        _tray?.Dispose();
        _tray = null;

        var signal = _showSettingsSignal;
        _showSettingsSignal = null;
        try
        {
            signal?.Set();
            signal?.Dispose();
        }
        catch (ObjectDisposedException)
        {
        }

        try
        {
            _mutex?.ReleaseMutex();
        }
        catch (ApplicationException)
        {
        }

        _mutex?.Dispose();
        _mutex = null;

        base.OnExit(e);
    }

    private void OnDispatcherUnhandledException(object sender, DispatcherUnhandledExceptionEventArgs e)
    {
        TraceLog.Write($"unhandled ui exception: {e.Exception}");
        WriteCrashReport(e.Exception, isTerminating: false);
        e.Handled = true;
    }

    private SettingsWindow? _settingsWindow;

    private void OpenSettings()
    {
        if (_settingsWindow is { IsLoaded: true })
        {
            _settingsWindow.Activate();
            return;
        }

        var settings = SettingsStore.Load();
        _settingsWindow = new SettingsWindow(settings, ApplySettings);
        _settingsWindow.Closed += (_, _) => _settingsWindow = null;
        _settingsWindow.Show();
        _settingsWindow.Activate();
    }

    private void ApplySettings(ScreenstopSettings settings)
    {
        settings.Normalize();
        SettingsStore.Save(settings);
        TraceLog.Write("settings saved from settings window");
        Theme.Apply(settings.Appearance);

        LaunchAtLogin.SetEnabled(settings.LaunchAtLogin);
        _tray?.SetVisible(settings.ShowTrayIcon);

        if (_hotkeys is not null)
        {
            _hotkeys.Reload(out var conflicts);
            if (conflicts.Count > 0)
            {
                string combos = string.Join(", ", conflicts.Select(HotkeyService.Describe));
                DiscardNotification("Hotkey conflict", $"{combos} could not be registered and are ignored.");
            }
        }
    }

    private static void WriteCrashReport(Exception? exception, bool isTerminating)
    {
        if (exception is null)
        {
            return;
        }

        var report = new CrashReport(
            DateTimeOffset.Now,
            AppVersion,
            RuntimeInformation.OSDescription,
            exception.ToString(),
            isTerminating);

        CrashLog.Write(report);
    }

    private static string AppVersion =>
        typeof(App).Assembly.GetName().Version?.ToString() ?? "unknown";
}
