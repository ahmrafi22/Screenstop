using System.Diagnostics;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Screenstop.App.Controls;
using Screenstop.App.Infrastructure;
using Screenstop.App.Theming;
using Screenstop.Core.Background;
using Screenstop.Core.Settings;

namespace Screenstop.App.Settings;

/// Preferences, laid out like Apple's Settings: a sidebar with tinted icon
/// tiles and grouped inset lists. Changes apply as soon as they are made.
internal sealed class SettingsWindow : Window
{
    internal enum Pane { General, Capture, Overlay, About }

    private readonly ScreenstopSettings _settings;
    private readonly Action<ScreenstopSettings> _onSave;
    private readonly OverlayCardLayoutStore _cardLayoutStore = new();
    private readonly ScrollViewer _scroller = new()
    {
        VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
        HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
    };

    private readonly Dictionary<Pane, UIElement> _panes = new();
    private readonly Dictionary<Pane, ToggleButton> _sidebarItems = new();
    private readonly Dictionary<string, ComboBox> _cardSlots = new();
    private readonly List<(HotkeyRecorderBox Box, Func<string> Current)> _recorders = new();
    private readonly DispatcherTimer _saveTimer;
    private bool _building = true;

    public SettingsWindow(ScreenstopSettings settings, Action<ScreenstopSettings> onSave)
    {
        _settings = settings;
        _onSave = onSave;

        Title = "Screenstop Settings";
        Width = 780;
        Height = 600;
        MinWidth = 680;
        MinHeight = 480;
        WindowStartupLocation = WindowStartupLocation.CenterScreen;
        ShowInTaskbar = true;
        Theme.Style(this);

        // Typing and dragging produce a stream of changes; write once it settles.
        _saveTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
        _saveTimer.Tick += (_, _) => Commit();
        Closing += (_, _) =>
        {
            if (_saveTimer.IsEnabled)
            {
                Commit();
            }
        };

        _panes[Pane.General] = BuildGeneralPane();
        _panes[Pane.Capture] = BuildCapturePane();
        _panes[Pane.Overlay] = BuildOverlayPane();
        _panes[Pane.About] = BuildAboutPane();

        Content = BuildLayout();
        ShowPane(Pane.General);
        _building = false;

        PreviewKeyDown += (_, e) =>
        {
            if (e.Key == Key.Escape && Keyboard.FocusedElement is not HotkeyRecorderBox)
            {
                Close();
            }
        };
    }

    private void Changed()
    {
        if (_building)
        {
            return;
        }

        _saveTimer.Stop();
        _saveTimer.Start();
    }

    private void Commit()
    {
        _saveTimer.Stop();
        try
        {
            _onSave(_settings);

            // Saving normalizes the settings (a duplicate shortcut falls back
            // to its default), so show what is actually in effect.
            foreach (var (box, current) in _recorders)
            {
                if (!box.IsKeyboardFocused)
                {
                    box.Text = current();
                }
            }
        }
        catch (Exception ex)
        {
            TraceLog.Write($"settings save failed: {ex}");
            MessageBox.Show(this, $"Could not save settings:\n{ex.Message}", "Screenstop", MessageBoxButton.OK, MessageBoxImage.Warning);
        }
    }

    // ---------------------------------------------------------------- layout

    private UIElement BuildLayout()
    {
        var items = new StackPanel { Margin = new Thickness(10, 12, 10, 12) };
        items.Children.Add(SidebarItem(Pane.General, "\uE713", Color.FromRgb(0x8E, 0x8E, 0x93), "General"));
        items.Children.Add(SidebarItem(Pane.Capture, "\uE722", Color.FromRgb(0x00, 0x7A, 0xFF), "Capture"));
        items.Children.Add(SidebarItem(Pane.Overlay, "\uE737", Color.FromRgb(0xAF, 0x52, 0xDE), "Preview Card"));
        items.Children.Add(SidebarItem(Pane.About, "\uE946", Color.FromRgb(0x34, 0xC7, 0x59), "About"));

        var sidebar = new Border { Width = 196, Child = items }.Themed(Border.BackgroundProperty, "Sd.Sidebar");

        var root = new DockPanel();
        DockPanel.SetDock(sidebar, Dock.Left);
        root.Children.Add(sidebar);
        root.Children.Add(_scroller);
        return root;
    }

    private ToggleButton SidebarItem(Pane pane, string glyph, Color tint, string title)
    {
        var tile = new Border
        {
            Width = 24,
            Height = 24,
            CornerRadius = new CornerRadius(6),
            Background = new SolidColorBrush(tint),
            Margin = new Thickness(0, 0, 10, 0),
            Child = Symbol(glyph, 13, Brushes.White),
        };
        var label = new StackPanel { Orientation = Orientation.Horizontal };
        label.Children.Add(tile);
        label.Children.Add(new TextBlock { Text = title, FontSize = 13, VerticalAlignment = VerticalAlignment.Center });

        var item = new ToggleButton
        {
            Content = label,
            Margin = new Thickness(0, 1, 0, 1),
            Focusable = true,
            Cursor = Cursors.Hand,
            Template = SidebarTemplate(),
        };
        item.SetResourceReference(ForegroundProperty, "Sd.Text");
        item.Click += (_, _) => ShowPane(pane);
        _sidebarItems[pane] = item;
        return item;
    }

    private static ControlTemplate SidebarTemplate()
    {
        var border = new FrameworkElementFactory(typeof(Border)) { Name = "Chrome" };
        border.SetValue(Border.CornerRadiusProperty, new CornerRadius(8));
        border.SetValue(Border.PaddingProperty, new Thickness(8, 6, 8, 6));
        border.SetValue(Border.BackgroundProperty, Brushes.Transparent);
        border.AppendChild(new FrameworkElementFactory(typeof(ContentPresenter)));

        var template = new ControlTemplate(typeof(ToggleButton)) { VisualTree = border };
        var hover = new Trigger { Property = IsMouseOverProperty, Value = true };
        hover.Setters.Add(new Setter(Border.BackgroundProperty, new DynamicResourceExtension("Sd.Panel"), "Chrome"));
        template.Triggers.Add(hover);
        var selected = new Trigger { Property = ToggleButton.IsCheckedProperty, Value = true };
        selected.Setters.Add(new Setter(Border.BackgroundProperty, new DynamicResourceExtension("Sd.PanelPressed"), "Chrome"));
        template.Triggers.Add(selected);
        return template;
    }

    internal void ShowPane(Pane pane)
    {
        foreach (var (key, item) in _sidebarItems)
        {
            item.IsChecked = key == pane;
        }

        _scroller.Content = _panes[pane];
        _scroller.ScrollToTop();
    }

    // ---------------------------------------------------------------- panes

    private UIElement BuildGeneralPane()
    {
        var stack = PaneStack("General");

        var appearance = new SegmentedControl(
            ("System", AppearanceMode.System),
            ("Light", AppearanceMode.Light),
            ("Dark", AppearanceMode.Dark))
        {
            Width = 210,
        };
        appearance.Select(_settings.Appearance, raise: false);
        appearance.SelectionChanged += tag =>
        {
            if (tag is AppearanceMode mode)
            {
                _settings.Appearance = mode;
                Theme.Apply(mode);
                Changed();
            }
        };
        stack.Children.Add(Group(null, null, Row("Appearance", null, appearance)));

        var folder = new TextBlock
        {
            Text = AbbreviatedPath(ResolveExportDirectory(_settings)),
            VerticalAlignment = VerticalAlignment.Center,
            TextTrimming = TextTrimming.CharacterEllipsis,
            MaxWidth = 250,
        }.Themed(TextBlock.ForegroundProperty, "Sd.TextMuted");

        var choose = LinkButton("Choose…", () =>
        {
            var dialog = new Microsoft.Win32.OpenFolderDialog
            {
                Title = "Choose Save Location",
                InitialDirectory = Directory.Exists(ResolveExportDirectory(_settings))
                    ? ResolveExportDirectory(_settings)
                    : SettingsStore.DefaultExportDirectoryPath,
            };
            if (dialog.ShowDialog(this) == true)
            {
                _settings.ExportDirectoryPath = dialog.FolderName;
                folder.Text = AbbreviatedPath(dialog.FolderName);
                Changed();
            }
        });
        var useDefault = LinkButton("Use Default", () =>
        {
            _settings.ExportDirectoryPath = string.Empty;
            folder.Text = AbbreviatedPath(SettingsStore.DefaultExportDirectoryPath);
            Changed();
        });
        var folderControls = new StackPanel { Orientation = Orientation.Horizontal };
        folderControls.Children.Add(folder);
        folderControls.Children.Add(choose);
        folderControls.Children.Add(useDefault);

        stack.Children.Add(Group("Save Location", null,
            Row("Folder", null, folderControls),
            Toggle("Save without asking", "Save writes straight to this folder instead of asking where to put the file.",
                _settings.EffectiveSaveButtonUsesFolder, v => _settings.SaveButtonUsesFolder = v)));

        stack.Children.Add(Group("System", null,
            Toggle("Launch at login", null, LaunchAtLogin.IsEnabled(), v => _settings.LaunchAtLogin = v),
            Toggle("Play sounds", "Shutter sound when a screenshot is taken.", _settings.PlaySounds, v => _settings.PlaySounds = v),
            Toggle("Show tray icon", "When hidden, open Screenstop again to get back here.", _settings.ShowTrayIcon, v => _settings.ShowTrayIcon = v)));

        stack.Children.Add(Group("Privacy", "Keeps preview cards and pinned images out of your screenshots when off.",
            Toggle("Include Screenstop in captures", null, _settings.IncludeAppWindowsInCaptures, v => _settings.IncludeAppWindowsInCaptures = v)));

        // The saved LaunchAtLogin flag mirrors what Windows actually has.
        _settings.LaunchAtLogin = LaunchAtLogin.IsEnabled();
        return stack;
    }

    private UIElement BuildCapturePane()
    {
        var stack = PaneStack("Capture");

        stack.Children.Add(Group("Keyboard Shortcuts", "Click a shortcut, then press the new keys. Backspace restores the default.",
            Row("Fullscreen", null, Recorder(() => _settings.FullscreenHotkey, HotkeyCombo.DefaultFullscreen, v => _settings.FullscreenHotkey = v)),
            Row("Window", null, Recorder(() => _settings.WindowHotkey, HotkeyCombo.DefaultWindow, v => _settings.WindowHotkey = v)),
            Row("Area", null, Recorder(() => _settings.AreaHotkey, HotkeyCombo.DefaultArea, v => _settings.AreaHotkey = v)),
            Row("Copy text from screen", null, Recorder(() => _settings.TextHotkey, HotkeyCombo.DefaultText, v => _settings.TextHotkey = v))));

        int[] delays = ScreenstopSettings.CaptureDelayOptions;
        stack.Children.Add(Group(null, null,
            Row("Self-timer", "Count down before the capture is taken.", Picker(
                ["Off", "3 seconds", "5 seconds", "10 seconds"],
                Math.Max(0, Array.IndexOf(delays, _settings.CaptureDelaySeconds)),
                i => _settings.CaptureDelaySeconds = delays[i]))));

        stack.Children.Add(Group("After Capture", null,
            Toggle("Show preview card", null, _settings.AfterCaptureShowOverlay, v => _settings.AfterCaptureShowOverlay = v),
            Toggle("Copy to clipboard", null, _settings.AutoCopy, v => _settings.AutoCopy = v),
            Toggle("Save to folder", null, _settings.AutoSave, v => _settings.AutoSave = v),
            Toggle("Open in Markup", "Jump straight into the annotation editor.", _settings.AfterCaptureAnnotate, v => _settings.AfterCaptureAnnotate = v)));

        var qualityValue = new TextBlock
        {
            Text = QualityText(_settings.CompressionQuality),
            Width = 40,
            TextAlignment = TextAlignment.Right,
            VerticalAlignment = VerticalAlignment.Center,
        }.Themed(TextBlock.ForegroundProperty, "Sd.TextMuted");
        var quality = new Slider
        {
            Minimum = ScreenstopSettings.MinQuality,
            Maximum = ScreenstopSettings.MaxQuality,
            Value = _settings.CompressionQuality,
            TickFrequency = 0.05,
            IsSnapToTickEnabled = true,
            IsMoveToPointEnabled = true,
            Width = 170,
            VerticalAlignment = VerticalAlignment.Center,
        };
        quality.SetResourceReference(StyleProperty, "Sd.Slider");
        quality.ValueChanged += (_, _) =>
        {
            _settings.CompressionQuality = quality.Value;
            qualityValue.Text = QualityText(quality.Value);
            Changed();
        };
        var qualityControls = new StackPanel { Orientation = Orientation.Horizontal };
        qualityControls.Children.Add(quality);
        qualityControls.Children.Add(qualityValue);
        var qualityRow = Row("JPEG quality", "Lower values make smaller files.", qualityControls);
        qualityRow.Visibility = _settings.ExportFormat == ExportFormat.Jpeg ? Visibility.Visible : Visibility.Collapsed;

        var format = new SegmentedControl(("PNG", ExportFormat.Png), ("JPEG", ExportFormat.Jpeg)) { Width = 140 };
        format.Select(_settings.ExportFormat, raise: false);
        format.SelectionChanged += tag =>
        {
            if (tag is not ExportFormat picked)
            {
                return;
            }

            _settings.ExportFormat = picked;
            _settings.AutoCompress = picked == ExportFormat.Jpeg;
            qualityRow.Visibility = picked == ExportFormat.Jpeg ? Visibility.Visible : Visibility.Collapsed;
            Changed();
        };

        var pattern = new TextBox { Text = _settings.FileNamePattern, Width = 220 };
        Placeholder.SetText(pattern, ScreenstopSettings.DefaultFileNamePattern);
        pattern.TextChanged += (_, _) =>
        {
            _settings.FileNamePattern = pattern.Text.Trim();
            Changed();
        };

        stack.Children.Add(Group("File Format", "Name tokens: {timestamp}  {date}  {time}  {type}",
            Row("Format", null, format),
            qualityRow,
            Row("File name", null, pattern)));

        return stack;
    }

    private UIElement BuildOverlayPane()
    {
        var stack = PaneStack("Preview Card");

        int[] delays = ScreenstopSettings.PreviewAutoCloseOptions;
        stack.Children.Add(Group(null, null,
            Row("Screen corner", "Where the card appears after a capture.", Picker(
                ["Top left", "Top right"],
                _settings.PreviewPosition == PreviewPosition.Left ? 0 : 1,
                i => _settings.PreviewPosition = i == 0 ? PreviewPosition.Left : PreviewPosition.Right)),
            Row("Dismiss automatically", "Waits while the pointer is over the card.", Picker(
                ["Never", "After 5 seconds", "After 10 seconds", "After 30 seconds", "After 1 minute"],
                Math.Max(0, Array.IndexOf(delays, _settings.PreviewAutoCloseSeconds)),
                i => _settings.PreviewAutoCloseSeconds = delays[i])),
            Toggle("Close after dragging", "Dismiss the card once you drag it into another app.",
                _settings.PreviewCloseAfterDragging, v => _settings.PreviewCloseAfterDragging = v)));

        var layout = _cardLayoutStore.Layout;
        var rows = new List<UIElement>
        {
            SlotRow("Top left", "TL", layout.TopLeading),
            SlotRow("Top right", "TR", layout.TopTrailing),
            SlotRow("Bottom left", "BL", layout.BottomLeading),
            SlotRow("Bottom right", "BR", layout.BottomTrailing),
        };
        for (int i = 0; i < OverlayCardLayout.MaxCenterActions; i++)
        {
            rows.Add(SlotRow($"Center button {i + 1}", $"C{i}", i < layout.Center.Count ? layout.Center[i] : null));
        }

        var reset = LinkButton("Reset to Default", () =>
        {
            var def = OverlayCardLayout.Default;
            bool building = _building;
            _building = true;
            _cardSlots["TL"].SelectedIndex = SlotIndex(def.TopLeading);
            _cardSlots["TR"].SelectedIndex = SlotIndex(def.TopTrailing);
            _cardSlots["BL"].SelectedIndex = SlotIndex(def.BottomLeading);
            _cardSlots["BR"].SelectedIndex = SlotIndex(def.BottomTrailing);
            for (int i = 0; i < OverlayCardLayout.MaxCenterActions; i++)
            {
                _cardSlots[$"C{i}"].SelectedIndex = SlotIndex(i < def.Center.Count ? def.Center[i] : null);
            }

            _building = building;
            SaveCardLayout();
        });
        reset.HorizontalAlignment = HorizontalAlignment.Left;
        reset.Margin = new Thickness(-8, 4, 0, 4);
        rows.Add(reset);

        stack.Children.Add(Group("Card Buttons", "Each action can appear once. Actions left out are hidden.", rows.ToArray()));
        return stack;
    }

    private FrameworkElement SlotRow(string title, string key, CardAction? current)
    {
        var options = new List<string> { "None" };
        options.AddRange(Enum.GetValues<CardAction>().Select(a => a.Title()));
        var combo = Picker(options.ToArray(), SlotIndex(current), _ => SaveCardLayout());
        _cardSlots[key] = combo;
        return Row(title, null, combo);
    }

    private static int SlotIndex(CardAction? action) => action is null ? 0 : (int)action + 1;

    private static CardAction? SlotAction(int selectedIndex) =>
        selectedIndex <= 0 ? null : (CardAction?)(selectedIndex - 1);

    private void SaveCardLayout()
    {
        if (_building || _cardSlots.Count < 4 + OverlayCardLayout.MaxCenterActions)
        {
            return;
        }

        var layout = new OverlayCardLayout
        {
            TopLeading = SlotAction(_cardSlots["TL"].SelectedIndex),
            TopTrailing = SlotAction(_cardSlots["TR"].SelectedIndex),
            BottomLeading = SlotAction(_cardSlots["BL"].SelectedIndex),
            BottomTrailing = SlotAction(_cardSlots["BR"].SelectedIndex),
            Center = new List<CardAction>(),
            Hidden = new List<CardAction>(),
        };
        for (int i = 0; i < OverlayCardLayout.MaxCenterActions; i++)
        {
            var action = SlotAction(_cardSlots[$"C{i}"].SelectedIndex);
            if (action is not null)
            {
                layout.Center.Add(action.Value);
            }
        }

        _cardLayoutStore.Save(layout);
    }

    /// The app icon itself, at its largest size, so the page and the taskbar match.
    private static Image Logo(double size)
    {
        var decoder = BitmapDecoder.Create(
            new Uri("pack://application:,,,/Assets/screenstop.ico"),
            BitmapCreateOptions.None,
            BitmapCacheOption.OnLoad);
        var image = new Image
        {
            Source = decoder.Frames.OrderByDescending(f => f.PixelWidth).First(),
            Width = size,
            Height = size,
            HorizontalAlignment = HorizontalAlignment.Center,
        };
        RenderOptions.SetBitmapScalingMode(image, BitmapScalingMode.HighQuality);
        return image;
    }

    private UIElement BuildAboutPane()
    {
        var stack = PaneStack("About");

        var header = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0, 6, 0, 18) };
        header.Children.Add(Logo(72));
        header.Children.Add(new TextBlock
        {
            Text = "Screenstop",
            FontSize = 22,
            FontWeight = FontWeights.Bold,
            HorizontalAlignment = HorizontalAlignment.Center,
            Margin = new Thickness(0, 12, 0, 2),
        });
        var version = typeof(SettingsWindow).Assembly.GetName().Version;
        header.Children.Add(new TextBlock
        {
            Text = $"Version {version?.ToString(3)}",
            HorizontalAlignment = HorizontalAlignment.Center,
        }.Themed(TextBlock.ForegroundProperty, "Sd.TextMuted"));
        stack.Children.Add(header);

        stack.Children.Add(Group("Support", "Screenshots stay on this PC. Screenstop has no upload or account.",
            Row("Trace log", null, LinkButton("Show", () => OpenFolderOrFile(TraceLogPath))),
            Row("Crash reports", null, LinkButton("Show", () => OpenFolderOrFile(CrashLog.DirectoryPath)))));

        return stack;
    }

    // ---------------------------------------------------------------- rows

    private static StackPanel PaneStack(string title)
    {
        var stack = new StackPanel { Margin = new Thickness(24, 18, 22, 10) };
        stack.Children.Add(new TextBlock
        {
            Text = title,
            FontSize = 22,
            FontWeight = FontWeights.Bold,
            Margin = new Thickness(2, 0, 0, 14),
        });
        return stack;
    }

    /// An inset grouped list: rows on one rounded card split by hairlines, with
    /// an optional header above and footnote below.
    private static UIElement Group(string? header, string? footnote, params UIElement[] rows)
    {
        var list = new StackPanel();
        for (int i = 0; i < rows.Length; i++)
        {
            if (i > 0)
            {
                var line = new Border { Height = 1 }.Themed(Border.BackgroundProperty, "Sd.BorderSoft");
                // A hidden row takes its separator with it.
                var row = rows[i];
                line.SetBinding(VisibilityProperty, new System.Windows.Data.Binding(nameof(Visibility)) { Source = row });
                list.Children.Add(line);
            }

            list.Children.Add(rows[i]);
        }

        var stack = new StackPanel { Margin = new Thickness(0, 0, 0, 18) };
        if (header is not null)
        {
            stack.Children.Add(Footnote(header, new Thickness(14, 0, 0, 6), FontWeights.SemiBold));
        }

        stack.Children.Add(new Border
        {
            CornerRadius = new CornerRadius(12),
            Padding = new Thickness(14, 0, 14, 0),
            Child = list,
        }.Themed(Border.BackgroundProperty, "Sd.BgRaised"));

        if (footnote is not null)
        {
            stack.Children.Add(Footnote(footnote, new Thickness(14, 6, 14, 0), FontWeights.Normal));
        }

        return stack;
    }

    private static TextBlock Footnote(string text, Thickness margin, FontWeight weight) => new TextBlock
    {
        Text = text,
        FontSize = 12,
        FontWeight = weight,
        TextWrapping = TextWrapping.Wrap,
        Margin = margin,
    }.Themed(TextBlock.ForegroundProperty, "Sd.TextMuted");

    private static FrameworkElement Row(string title, string? subtitle, FrameworkElement control)
    {
        var label = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 14, 0) };
        label.Children.Add(new TextBlock { Text = title, FontSize = 13 });
        if (subtitle is not null)
        {
            label.Children.Add(Footnote(subtitle, new Thickness(0, 1, 0, 0), FontWeights.Normal));
        }

        var grid = new Grid { MinHeight = 44 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        label.Margin = new Thickness(0, 8, 14, 8);
        control.VerticalAlignment = VerticalAlignment.Center;
        Grid.SetColumn(control, 1);
        grid.Children.Add(label);
        grid.Children.Add(control);
        return grid;
    }

    private FrameworkElement Toggle(string title, string? subtitle, bool value, Action<bool> apply)
    {
        var toggle = new SwitchToggle { IsChecked = value };
        System.Windows.Automation.AutomationProperties.SetName(toggle, title);
        toggle.Checked += (_, _) => { apply(true); Changed(); };
        toggle.Unchecked += (_, _) => { apply(false); Changed(); };
        return Row(title, subtitle, toggle);
    }

    private ComboBox Picker(string[] items, int selectedIndex, Action<int> apply)
    {
        var combo = new ComboBox { Width = 170 };
        combo.SetResourceReference(StyleProperty, "Sd.ComboBox");
        foreach (var item in items)
        {
            combo.Items.Add(item);
        }

        combo.SelectedIndex = Math.Clamp(selectedIndex, 0, items.Length - 1);
        combo.SelectionChanged += (_, _) =>
        {
            if (!_building && combo.SelectedIndex >= 0)
            {
                apply(combo.SelectedIndex);
                Changed();
            }
        };
        return combo;
    }

    private HotkeyRecorderBox Recorder(Func<string> current, string fallback, Action<string> apply)
    {
        var box = new HotkeyRecorderBox(current(), fallback) { Width = 170 };
        _recorders.Add((box, current));
        box.ComboChanged += (_, combo) =>
        {
            apply(combo);
            Changed();
        };
        return box;
    }

    private static Button LinkButton(string text, Action click)
    {
        var button = new Button { Content = text, Padding = new Thickness(8, 4, 8, 4) };
        button.SetResourceReference(StyleProperty, "Sd.LinkButton");
        button.Click += (_, _) => click();
        return button;
    }

    private static TextBlock Symbol(string glyph, double size, Brush brush) => new()
    {
        Text = glyph,
        FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"),
        FontSize = size,
        Foreground = brush,
        HorizontalAlignment = HorizontalAlignment.Center,
        VerticalAlignment = VerticalAlignment.Center,
    };

    // ---------------------------------------------------------------- helpers

    private static string ResolveExportDirectory(ScreenstopSettings settings) =>
        string.IsNullOrWhiteSpace(settings.ExportDirectoryPath)
            ? SettingsStore.DefaultExportDirectoryPath
            : settings.ExportDirectoryPath;

    private static string AbbreviatedPath(string path)
    {
        string home = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        return path.StartsWith(home, StringComparison.OrdinalIgnoreCase) ? "~" + path[home.Length..] : path;
    }

    private static string QualityText(double value) => $"{value:P0}";

    private static string TraceLogPath => Path.Combine(Path.GetTempPath(), "Screenstop", "trace.log");

    private static void OpenFolderOrFile(string path)
    {
        try
        {
            if (File.Exists(path))
            {
                Process.Start(new ProcessStartInfo("explorer.exe", $"/select,\"{path}\"") { UseShellExecute = true });
            }
            else
            {
                Directory.CreateDirectory(path);
                Process.Start(new ProcessStartInfo("explorer.exe", $"\"{path}\"") { UseShellExecute = true });
            }
        }
        catch (Exception ex)
        {
            TraceLog.Write($"could not open '{path}': {ex.Message}");
        }
    }
}
