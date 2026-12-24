using System.Diagnostics;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Microsoft.VisualBasic.FileIO;
using Screenstop.App.Editor;
using Screenstop.App.Infrastructure;
using Screenstop.App.Pin;
using Screenstop.App.Preview;
using Screenstop.App.Theming;
using Screenstop.Capture;
using Screenstop.Core.Annotations;
using Screenstop.Core.Settings;
using Screenstop.Rendering;

namespace Screenstop.App.Library;

/// <summary>
/// The saved screenshots as a Photos-style grid grouped by day. Click to mark
/// up; hover for copy, pin and delete.
/// </summary>
internal sealed class LibraryWindow : Window
{
    private const int PageSize = 120;
    private const double TileWidth = 196;
    private const double TileHeight = 132;

    private readonly StackPanel _content = new() { Margin = new Thickness(22, 0, 12, 20) };
    private readonly TextBlock _subtitle = new() { FontSize = 12 };
    private List<FileInfo> _files = new();
    private int _shown = PageSize;
    private int _generation;
    private readonly string? _directoryOverride;

    public LibraryWindow(string? directory = null)
    {
        _directoryOverride = directory;
        Title = "Screenstop Screenshots";
        Width = 900;
        Height = 640;
        MinWidth = 480;
        MinHeight = 360;
        WindowStartupLocation = WindowStartupLocation.CenterScreen;
        Theme.Style(this);

        var heading = new StackPanel();
        heading.Children.Add(new TextBlock { Text = "Screenshots", FontSize = 26, FontWeight = FontWeights.Bold });
        _subtitle.SetResourceReference(TextBlock.ForegroundProperty, "Sd.TextMuted");
        heading.Children.Add(_subtitle);

        var buttons = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            VerticalAlignment = VerticalAlignment.Center,
        };
        buttons.Children.Add(TextButton("Refresh", Reload));
        var folder = TextButton("Open Folder", () => Launch("explorer.exe", $"\"{ExportDirectory()}\""));
        folder.Margin = new Thickness(8, 0, 0, 0);
        buttons.Children.Add(folder);

        var header = new DockPanel { Margin = new Thickness(22, 16, 22, 12), LastChildFill = false };
        DockPanel.SetDock(buttons, Dock.Right);
        header.Children.Add(buttons);
        header.Children.Add(heading);

        var root = new DockPanel();
        DockPanel.SetDock(header, Dock.Top);
        root.Children.Add(header);
        root.Children.Add(new ScrollViewer
        {
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            Content = _content,
        });
        Content = root;

        KeyDown += (_, e) =>
        {
            if (e.Key == Key.F5)
            {
                Reload();
            }
            else if (e.Key == Key.Escape)
            {
                Close();
            }
        };
        Loaded += (_, _) => Reload();
    }

    private static string ExportDirectory()
    {
        var settings = SettingsStore.Load();
        string directory = string.IsNullOrWhiteSpace(settings.ExportDirectoryPath)
            ? SettingsStore.DefaultExportDirectoryPath
            : settings.ExportDirectoryPath;
        try
        {
            Directory.CreateDirectory(directory);
        }
        catch (Exception ex)
        {
            TraceLog.Write($"library: cannot create {directory}: {ex.Message}");
        }

        return directory;
    }

    public async void Reload()
    {
        int generation = ++_generation;
        string directory = _directoryOverride ?? ExportDirectory();
        var files = await Task.Run(() =>
        {
            try
            {
                return new DirectoryInfo(directory)
                    .EnumerateFiles()
                    .Where(f => IsImage(f.Extension))
                    .OrderByDescending(f => f.LastWriteTime)
                    .ToList();
            }
            catch (Exception ex)
            {
                TraceLog.Write($"library: cannot list {directory}: {ex.Message}");
                return new List<FileInfo>();
            }
        });

        if (generation != _generation)
        {
            return;
        }

        _files = files;
        Render();
    }

    private static bool IsImage(string extension) =>
        extension.Equals(".png", StringComparison.OrdinalIgnoreCase)
        || extension.Equals(".jpg", StringComparison.OrdinalIgnoreCase)
        || extension.Equals(".jpeg", StringComparison.OrdinalIgnoreCase);

    private void Render()
    {
        _content.Children.Clear();
        _subtitle.Text = _files.Count == 1 ? "1 item" : $"{_files.Count} items";

        if (_files.Count == 0)
        {
            _content.Children.Add(EmptyState());
            return;
        }

        var pending = new List<(Image Target, string Path)>();
        WrapPanel? grid = null;
        string? day = null;
        foreach (var file in _files.Take(_shown))
        {
            string label = DayLabel(file.LastWriteTime.Date);
            if (label != day)
            {
                day = label;
                _content.Children.Add(new TextBlock
                {
                    Text = label,
                    FontSize = 14,
                    FontWeight = FontWeights.SemiBold,
                    Margin = new Thickness(0, 6, 0, 8),
                });
                grid = new WrapPanel();
                _content.Children.Add(grid);
            }

            var image = new Image { Stretch = Stretch.UniformToFill };
            RenderOptions.SetBitmapScalingMode(image, BitmapScalingMode.HighQuality);
            grid!.Children.Add(Tile(file, image));
            pending.Add((image, file.FullName));
        }

        if (_files.Count > _shown)
        {
            var more = TextButton("Show More", () =>
            {
                _shown += PageSize;
                Render();
            });
            more.HorizontalAlignment = HorizontalAlignment.Center;
            _content.Children.Add(more);
        }

        LoadThumbnails(pending, _generation);
    }

    /// Decodes off the UI thread so a folder full of 4K captures stays smooth.
    private async void LoadThumbnails(List<(Image Target, string Path)> pending, int generation)
    {
        foreach (var (target, path) in pending)
        {
            if (generation != _generation || !IsLoaded)
            {
                return;
            }

            target.Source = await Task.Run(() => Thumbnail(path));
        }
    }

    private static BitmapImage? Thumbnail(string path)
    {
        try
        {
            using var stream = File.OpenRead(path);
            var image = new BitmapImage();
            image.BeginInit();
            image.CacheOption = BitmapCacheOption.OnLoad;
            image.DecodePixelWidth = 420;
            image.StreamSource = stream;
            image.EndInit();
            image.Freeze();
            return image;
        }
        catch (Exception)
        {
            return null;
        }
    }

    private FrameworkElement Tile(FileInfo file, Image image)
    {
        string path = file.FullName;

        var actions = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Bottom,
            Margin = new Thickness(6),
            Visibility = Visibility.Collapsed,
        };
        actions.Children.Add(RoundButton("\uE8C8", "Copy", () => Copy(path)));
        actions.Children.Add(RoundButton("\uE718", "Pin", () => Pin(path)));
        actions.Children.Add(RoundButton("\uE74D", "Move to Recycle Bin", () => Delete(path)));

        var surface = new Grid
        {
            Width = TileWidth,
            Height = TileHeight,
            Clip = new RectangleGeometry(new Rect(0, 0, TileWidth, TileHeight), 12, 12),
        };
        var backdrop = new Border();
        backdrop.SetResourceReference(Border.BackgroundProperty, "Sd.Panel");
        surface.Children.Add(backdrop);
        surface.Children.Add(image);
        surface.Children.Add(actions);

        var ring = new Border
        {
            BorderThickness = new Thickness(2),
            BorderBrush = Brushes.Transparent,
            CornerRadius = new CornerRadius(14),
            Margin = new Thickness(0, 0, 8, 8),
            Cursor = Cursors.Hand,
            Child = surface,
            ToolTip = $"{file.Name}\n{file.LastWriteTime:t}",
        };
        ring.MouseEnter += (_, _) =>
        {
            ring.BorderBrush = Theme.Brush("Sd.Accent");
            actions.Visibility = Visibility.Visible;
        };
        ring.MouseLeave += (_, _) =>
        {
            ring.BorderBrush = Brushes.Transparent;
            actions.Visibility = Visibility.Collapsed;
        };
        ring.MouseLeftButtonUp += (_, _) => Edit(path);

        var menu = new ContextMenu();
        AddMenu(menu, "Open in Markup", () => Edit(path));
        AddMenu(menu, "Copy", () => Copy(path));
        AddMenu(menu, "Copy Text", () => CopyText(path));
        AddMenu(menu, "Pin", () => Pin(path));
        AddMenu(menu, "Show in Explorer", () => Launch("explorer.exe", $"/select,\"{path}\""));
        menu.Items.Add(new Separator());
        AddMenu(menu, "Move to Recycle Bin", () => Delete(path));
        ring.ContextMenu = menu;
        return ring;
    }

    private static void AddMenu(ContextMenu menu, string header, Action action)
    {
        var item = new MenuItem { Header = header };
        item.Click += (_, _) => action();
        menu.Items.Add(item);
    }

    private void Edit(string path)
    {
        if (!File.Exists(path))
        {
            Reload();
            return;
        }

        new AnnotationEditorWindow(path).Show();
    }

    private static async void Copy(string path)
    {
        try
        {
            await Task.Run(() =>
            {
                using var bitmap = AnnotationExport.LoadComposited(path)
                    ?? throw new InvalidOperationException("Could not load the image.");
                ClipboardService.SetImage(bitmap);
            });
            Hud.Show("Copied");
        }
        catch (Exception ex)
        {
            Hud.Show("Copy Failed", ex.Message);
        }
    }

    private static async void CopyText(string path)
    {
        try
        {
            string text = await Task.Run(async () =>
            {
                using var bitmap = AnnotationExport.LoadComposited(path)
                    ?? throw new InvalidOperationException("Could not load the image.");
                return await TextRecognizer.RecognizeAsync(bitmap);
            });
            TextRecognition.Deliver(text);
        }
        catch (Exception ex)
        {
            Hud.Show("Copy Text Failed", ex.Message);
        }
    }

    private static void Pin(string path)
    {
        if (BitmapSourceConverter.FromFileComposited(path) is { } image)
        {
            PinWindow.Show(image);
        }
    }

    /// Recycle Bin rather than a permanent delete, so a slip can be undone.
    private void Delete(string path)
    {
        try
        {
            FileSystem.DeleteFile(path, UIOption.OnlyErrorDialogs, RecycleOption.SendToRecycleBin);
            string sidecar = AnnotationDocument.SidecarPathFor(path);
            if (File.Exists(sidecar))
            {
                FileSystem.DeleteFile(sidecar, UIOption.OnlyErrorDialogs, RecycleOption.SendToRecycleBin);
            }

            Hud.Show("Moved to Recycle Bin", Path.GetFileName(path));
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or OperationCanceledException)
        {
            TraceLog.Write($"library: delete failed: {ex.Message}");
            Hud.Show("Could Not Delete", ex.Message);
        }

        Reload();
    }

    private static UIElement EmptyState()
    {
        var stack = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0, 110, 0, 0) };
        var glyph = new TextBlock
        {
            Text = "\uE91B",
            FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"),
            FontSize = 46,
            HorizontalAlignment = HorizontalAlignment.Center,
        };
        glyph.SetResourceReference(TextBlock.ForegroundProperty, "Sd.TextMuted");
        stack.Children.Add(glyph);
        stack.Children.Add(new TextBlock
        {
            Text = "No Screenshots Yet",
            FontSize = 18,
            FontWeight = FontWeights.SemiBold,
            HorizontalAlignment = HorizontalAlignment.Center,
            Margin = new Thickness(0, 12, 0, 4),
        });
        var hint = new TextBlock
        {
            Text = "Screenshots you save appear here.",
            HorizontalAlignment = HorizontalAlignment.Center,
        };
        hint.SetResourceReference(TextBlock.ForegroundProperty, "Sd.TextMuted");
        stack.Children.Add(hint);
        return stack;
    }

    private static string DayLabel(DateTime day)
    {
        var today = DateTime.Today;
        if (day == today)
        {
            return "Today";
        }

        if (day == today.AddDays(-1))
        {
            return "Yesterday";
        }

        return day.Year == today.Year ? day.ToString("dddd, d MMMM") : day.ToString("d MMMM yyyy");
    }

    private static Button TextButton(string label, Action click)
    {
        var button = new Button { Content = label };
        button.SetResourceReference(StyleProperty, "Sd.Button");
        button.Click += (_, _) => click();
        return button;
    }

    private static Button RoundButton(string glyph, string tip, Action click)
    {
        var button = new Button
        {
            Content = new TextBlock
            {
                Text = glyph,
                FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"),
                FontSize = 12,
            },
            Width = 28,
            Height = 28,
            Margin = new Thickness(4, 0, 0, 0),
            ToolTip = tip,
            Focusable = false,
            Cursor = Cursors.Hand,
        };

        var border = new FrameworkElementFactory(typeof(Border));
        border.SetValue(Border.CornerRadiusProperty, new CornerRadius(14));
        border.SetResourceReference(Border.BackgroundProperty, "Sd.Glass");
        var presenter = new FrameworkElementFactory(typeof(ContentPresenter));
        presenter.SetValue(ContentPresenter.HorizontalAlignmentProperty, HorizontalAlignment.Center);
        presenter.SetValue(ContentPresenter.VerticalAlignmentProperty, VerticalAlignment.Center);
        border.AppendChild(presenter);
        button.Template = new ControlTemplate(typeof(Button)) { VisualTree = border };
        button.SetResourceReference(ForegroundProperty, "Sd.Text");

        // Keep the click from also opening the tile behind it.
        button.PreviewMouseLeftButtonUp += (_, e) =>
        {
            e.Handled = true;
            button.ReleaseMouseCapture();
            click();
        };
        return button;
    }

    private static void Launch(string file, string arguments)
    {
        try
        {
            Process.Start(new ProcessStartInfo(file, arguments) { UseShellExecute = true });
        }
        catch (Exception ex)
        {
            TraceLog.Write($"library: launch failed: {ex.Message}");
        }
    }
}
