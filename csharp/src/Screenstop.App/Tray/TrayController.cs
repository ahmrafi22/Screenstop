using System;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using H.NotifyIcon;
using Screenstop.Core.Settings;

namespace Screenstop.App.Tray;

internal sealed class TrayController : IDisposable
{
    private const string IconUri = "pack://application:,,,/Assets/screenstop.ico";

    private TaskbarIcon? _icon;

    /// Tray menu callbacks (mac MenuBarView parity, minus recording/cloud).
    public sealed record TrayActions(
        Action? OpenSettings,
        Action? CaptureFullscreen,
        Action? CaptureWindow,
        Action? CaptureArea,
        Action? CaptureText,
        Action? OpenLibrary,
        Action? OpenImage,
        Action? EditClipboard,
        Action? PinClipboard,
        Action? OpenScreenshotsFolder);

    public void Initialize(TrayActions actions)
    {
        var icon = new TaskbarIcon
        {
            ToolTipText = "Screenstop",
            IconSource = BitmapFrame.Create(new Uri(IconUri, UriKind.Absolute)),
            ContextMenu = BuildMenu(actions),
            Visibility = Visibility.Visible,
        };

        icon.ForceCreate();

        _icon = icon;
    }

    /// Shows or hides the tray icon (mac showMenuBarIcon parity). Hotkeys keep
    /// working while hidden; relaunching Screenstop reopens Settings.
    public void SetVisible(bool visible)
    {
        if (_icon is null)
        {
            return;
        }

        if (visible && !_icon.IsCreated)
        {
            _icon.ForceCreate();
        }

        _icon.Visibility = visible ? Visibility.Visible : Visibility.Collapsed;
    }

    private static ContextMenu BuildMenu(TrayActions actions)
    {
        var menu = new ContextMenu();

        var fullscreen = AddItem(menu, "Capture Fullscreen", "\uE7F4", actions.CaptureFullscreen);
        var window = AddItem(menu, "Capture Window", "\uE737", actions.CaptureWindow);
        var area = AddItem(menu, "Capture Area", "\uE7A8", actions.CaptureArea);
        var text = AddItem(menu, "Capture Text", "\uE8D2", actions.CaptureText);
        menu.Items.Add(new Separator());
        AddItem(menu, "Screenshots", "\uE91B", actions.OpenLibrary);
        AddItem(menu, "Open Image in Markup\u2026", "\uE8E5", actions.OpenImage);
        var edit = AddItem(menu, "Mark Up Clipboard", "\uE70F", actions.EditClipboard);
        var pin = AddItem(menu, "Pin Clipboard", "\uE718", actions.PinClipboard);
        menu.Items.Add(new Separator());
        AddItem(menu, "Open Screenshots Folder", "\uE8B7", actions.OpenScreenshotsFolder);
        AddItem(menu, "Settings\u2026", "\uE713", actions.OpenSettings);
        menu.Items.Add(new Separator());
        AddItem(menu, "Quit Screenstop", "\uE7E8", () => Application.Current.Shutdown());

        // Shortcuts can change and the clipboard certainly does, so both are
        // refreshed each time the menu opens.
        menu.Opened += (_, _) =>
        {
            var settings = SettingsStore.Load();
            SetGesture(fullscreen, settings.FullscreenHotkey);
            SetGesture(window, settings.WindowHotkey);
            SetGesture(area, settings.AreaHotkey);
            SetGesture(text, settings.TextHotkey);

            bool hasImage = false;
            try
            {
                hasImage = Clipboard.ContainsImage();
            }
            catch (Exception)
            {
            }

            if (edit is not null)
            {
                edit.IsEnabled = hasImage;
            }

            if (pin is not null)
            {
                pin.IsEnabled = hasImage;
            }
        };

        return menu;
    }

    private static void SetGesture(MenuItem? item, string gesture)
    {
        if (item is not null)
        {
            item.InputGestureText = gesture;
        }
    }

    private static MenuItem? AddItem(ContextMenu menu, string header, string glyph, Action? action)
    {
        if (action is null)
        {
            return null;
        }

        var item = new MenuItem
        {
            Header = header,
            Icon = new TextBlock
            {
                Text = glyph,
                FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"),
                FontSize = 14,
            },
        };
        item.Click += (_, _) => action();
        menu.Items.Add(item);
        return item;
    }

    public void Dispose()
    {
        _icon?.Dispose();
        _icon = null;
    }
}
