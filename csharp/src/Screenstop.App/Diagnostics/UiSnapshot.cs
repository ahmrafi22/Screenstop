using System.IO;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Screenstop.App.AreaSelect;
using Screenstop.App.Editor;
using Screenstop.App.Library;
using Screenstop.App.Preview;
using Screenstop.App.Settings;
using Screenstop.App.Theming;
using Screenstop.Capture;
using Screenstop.Core.Annotations;
using Screenstop.Core.Background;
using Screenstop.Core.Geometry;
using Screenstop.Core.Preview;
using Screenstop.Core.Settings;
using SkiaSharp;

namespace Screenstop.App.Diagnostics;

/// <summary>
/// <c>Screenstop.exe --self-test &lt;folder&gt;</c> renders each screen to a PNG
/// without touching the tray, hotkeys or saved settings, so the UI can be
/// checked (and compared with the Rust port) without clicking through it.
/// </summary>
internal static class UiSnapshot
{
    public static int Run(string directory)
    {
        var report = new List<string>();
        Directory.CreateDirectory(directory);
        string samples = Path.Combine(directory, "samples");
        Directory.CreateDirectory(samples);
        string sample = Path.Combine(samples, "Screenstop_sample.png");
        WriteSample(sample, 1280, 720, new SKColor(0x2B, 0x58, 0x76), new SKColor(0x4E, 0x43, 0x76));
        WriteSample(Path.Combine(samples, "Screenstop_second.png"), 900, 900, new SKColor(0xF7, 0x97, 0x1E), new SKColor(0xFF, 0xD2, 0x00));

        foreach (var (mode, suffix) in new[] { (AppearanceMode.Light, "light"), (AppearanceMode.Dark, "dark") })
        {
            Theme.Apply(mode);
            Step(report, $"settings-{suffix}", () =>
            {
                var window = new SettingsWindow(SettingsStore.Load(), _ => { });
                Open(window);
                foreach (var pane in Enum.GetValues<SettingsWindow.Pane>())
                {
                    window.ShowPane(pane);
                    Wait(400);
                    Save(window, Path.Combine(directory, $"settings-{pane.ToString().ToLowerInvariant()}-{suffix}.png"));
                }

                window.Close();
            });

            Step(report, $"library-{suffix}", () =>
            {
                var window = new LibraryWindow(samples);
                Open(window);
                Wait(900);
                Save(window, Path.Combine(directory, $"library-{suffix}.png"));
                window.Close();
            });

            Step(report, $"editor-{suffix}", () =>
            {
                var document = new AnnotationDocument
                {
                    Background = new BackgroundSettings { Style = BackgroundStyle.Gradient(BackgroundGradient.Presets[0].GradientId) },
                };
                document.Save(sample);
                var window = new AnnotationEditorWindow(sample);
                Open(window);
                Wait(500);
                Save(window, Path.Combine(directory, $"editor-{suffix}.png"));
                window.Close();
                File.Delete(AnnotationDocument.SidecarPathFor(sample));
            });
        }

        Step(report, "preview", () =>
        {
            var window = new PreviewPanelWindow();
            var entry = new PreviewEntry(sample, null, "area", DateTimeOffset.Now);
            window.Width = PreviewPanelWindow.CardWidthDip + (2 * PreviewPanelWindow.ShadowPaddingDip);
            window.Height = PreviewPanelWindow.CardHeightDip + (2 * PreviewPanelWindow.ShadowPaddingDip);
            Open(window);
            window.SetCards([(entry, BitmapSourceConverter.FromFile(sample, 480))], OverlayCardLayout.Default, dockRight: true, 3);
            Wait(700);
            Save(window, Path.Combine(directory, "preview.png"), Colors.Gray);
            window.RevealHover();
            Wait(300);
            Save(window, Path.Combine(directory, "preview-hover.png"), Colors.Gray);
            window.Close();
        });

        Step(report, "area-overlay", () =>
        {
            using var frozen = SKBitmap.Decode(sample);
            var monitor = new MonitorInfo(IntPtr.Zero, "sample", new PixelRect(0, 0, 1280, 720), true);
            var overlay = new AreaSelectionOverlay(monitor, 1, 1, frozen, "Drag to capture  \u00B7  Esc cancel");
            Open(overlay);
            overlay.Demonstrate(new Point(330, 200), new Point(820, 520));
            Wait(200);
            Save(overlay, Path.Combine(directory, "area-overlay.png"));
            overlay.Close();
        });

        File.WriteAllLines(Path.Combine(directory, "report.txt"), report);
        return report.Any(line => line.StartsWith("FAIL", StringComparison.Ordinal)) ? 1 : 0;
    }

    private static void Step(List<string> report, string name, Action action)
    {
        try
        {
            action();
            report.Add($"ok   {name}");
        }
        catch (Exception ex)
        {
            report.Add($"FAIL {name}: {ex}");
        }
    }

    private static void Open(Window window)
    {
        window.WindowStartupLocation = WindowStartupLocation.Manual;
        window.ShowActivated = false;
        window.ShowInTaskbar = false;
        window.Left = -20000;
        window.Top = -20000;
        window.Show();
        Wait(150);
    }

    private static void Wait(int milliseconds)
    {
        var frame = new DispatcherFrame();
        var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(milliseconds) };
        timer.Tick += (_, _) =>
        {
            timer.Stop();
            frame.Continue = false;
        };
        timer.Start();
        Dispatcher.PushFrame(frame);
    }

    private static void Save(Window window, string path, Color? ground = null)
    {
        window.UpdateLayout();
        var root = (FrameworkElement)window.Content;
        double width = root.ActualWidth + root.Margin.Left + root.Margin.Right;
        double height = root.ActualHeight + root.Margin.Top + root.Margin.Bottom;
        var visual = new DrawingVisual();
        using (var context = visual.RenderOpen())
        {
            Brush fill = ground is { } color ? new SolidColorBrush(color) : window.Background;
            context.DrawRectangle(fill, null, new Rect(0, 0, width, height));
        }

        var target = new RenderTargetBitmap((int)Math.Ceiling(width), (int)Math.Ceiling(height), 96, 96, PixelFormats.Pbgra32);
        target.Render(visual);
        target.Render(root);
        var encoder = new PngBitmapEncoder();
        encoder.Frames.Add(BitmapFrame.Create(target));
        using var stream = File.Create(path);
        encoder.Save(stream);
    }

    private static void WriteSample(string path, int width, int height, SKColor from, SKColor to)
    {
        using var bitmap = new SKBitmap(width, height, SKColorType.Bgra8888, SKAlphaType.Opaque);
        using var canvas = new SKCanvas(bitmap);
        using var paint = new SKPaint
        {
            Shader = SKShader.CreateLinearGradient(new SKPoint(0, 0), new SKPoint(width, height), [from, to], SKShaderTileMode.Clamp),
        };
        canvas.DrawRect(0, 0, width, height, paint);
        using var card = new SKPaint { Color = new SKColor(255, 255, 255, 235), IsAntialias = true };
        canvas.DrawRoundRect(width * 0.12f, height * 0.16f, width * 0.76f, height * 0.68f, 24, 24, card);
        using var text = new SKPaint { Color = new SKColor(0x1C, 0x1C, 0x1E), IsAntialias = true, TextSize = height * 0.07f };
        canvas.DrawText("Screenstop sample capture", width * 0.18f, height * 0.33f, text);
        text.TextSize = height * 0.045f;
        canvas.DrawText("The quick brown fox jumps over the lazy dog 0123456789", width * 0.18f, height * 0.46f, text);
        using var data = bitmap.Encode(SKEncodedImageFormat.Png, 100);
        using var stream = File.Create(path);
        data.SaveTo(stream);
    }
}
