using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using Microsoft.Win32;
using Screenstop.Core.Settings;

namespace Screenstop.App.Theming;

/// <summary>
/// The app palette (Apple system colours, light and dark). Brushes are
/// published into the application resources; XAML reads them through
/// DynamicResource, so switching appearance repaints open windows.
/// </summary>
internal static class Theme
{
    // Key, light, dark (AARRGGBB).
    private static readonly (string Key, uint Light, uint Dark)[] Palette =
    [
        ("Sd.Bg", 0xFFF2F2F7, 0xFF1C1C1E),
        ("Sd.BgRaised", 0xFFFFFFFF, 0xFF2C2C2E),
        ("Sd.Sidebar", 0xFFE9E9EF, 0xFF242426),
        ("Sd.Panel", 0x1F787880, 0x3D767680),
        ("Sd.PanelHover", 0x2E787880, 0x52767680),
        ("Sd.PanelPressed", 0x42787880, 0x66767680),
        ("Sd.Border", 0x4A3C3C43, 0x99545458),
        ("Sd.BorderSoft", 0x1F3C3C43, 0x59545458),
        ("Sd.Text", 0xFF1C1C1E, 0xFFFFFFFF),
        ("Sd.TextMuted", 0xFF86868B, 0xFF98989F),
        ("Sd.SectionText", 0xFF6D6D72, 0xFFAEAEB2),
        ("Sd.Accent", 0xFF007AFF, 0xFF0A84FF),
        ("Sd.AccentHover", 0xFF0A6FE3, 0xFF3D9BFF),
        ("Sd.AccentPressed", 0xFF005FC7, 0xFF0A6FD6),
        ("Sd.AccentSoft", 0x24007AFF, 0x3D0A84FF),
        ("Sd.Green", 0xFF34C759, 0xFF30D158),
        ("Sd.Danger", 0xFFFF3B30, 0xFFFF453A),
        ("Sd.DangerSoft", 0x1FFF3B30, 0x33FF453A),
        ("Sd.FieldFill", 0x17787880, 0x3D767680),
        ("Sd.FieldHover", 0x26787880, 0x52767680),
        ("Sd.Groove", 0x33787880, 0x5C787880),
        ("Sd.SegmentTile", 0xFFFFFFFF, 0xFF636366),
        ("Sd.Menu", 0xFFFBFBFD, 0xFF2C2C2E),
        ("Sd.Canvas", 0xFFE3E3E9, 0xFF121214),
        ("Sd.Glass", 0xEBFFFFFF, 0xEB2C2C2E),
    ];

    private static AppearanceMode _mode = AppearanceMode.System;
    private static bool _listening;

    public static bool IsDark { get; private set; }

    public static event Action? Changed;

    public static void Apply(AppearanceMode mode)
    {
        _mode = mode;
        if (!_listening)
        {
            _listening = true;
            SystemEvents.UserPreferenceChanged += OnUserPreferenceChanged;
        }

        bool dark = mode == AppearanceMode.Dark || (mode == AppearanceMode.System && SystemUsesDarkTheme());
        var resources = Application.Current.Resources;
        bool first = !resources.Contains("Sd.Bg");
        if (!first && dark == IsDark)
        {
            return;
        }

        IsDark = dark;
        foreach (var (key, light, darkValue) in Palette)
        {
            var brush = new SolidColorBrush(FromArgb(dark ? darkValue : light));
            brush.Freeze();
            resources[key] = brush;
        }

        Changed?.Invoke();
    }

    public static void Shutdown()
    {
        if (_listening)
        {
            SystemEvents.UserPreferenceChanged -= OnUserPreferenceChanged;
            _listening = false;
        }
    }

    public static Brush Brush(string key) => (Brush)Application.Current.Resources[key];

    public static Color Color(string key) => ((SolidColorBrush)Application.Current.Resources[key]).Color;

    /// <summary>Binds a property to a palette entry so it follows appearance changes.</summary>
    public static T Themed<T>(this T element, DependencyProperty property, string key)
        where T : FrameworkElement
    {
        element.SetResourceReference(property, key);
        return element;
    }

    private static Color FromArgb(uint argb) => System.Windows.Media.Color.FromArgb(
        (byte)(argb >> 24), (byte)(argb >> 16), (byte)(argb >> 8), (byte)argb);

    private static void OnUserPreferenceChanged(object sender, UserPreferenceChangedEventArgs e)
    {
        if (e.Category == UserPreferenceCategory.General && _mode == AppearanceMode.System)
        {
            Application.Current?.Dispatcher.BeginInvoke(() => Apply(_mode));
        }
    }

    private static bool SystemUsesDarkTheme()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(
                @"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
            return key?.GetValue("AppsUseLightTheme") is int light && light == 0;
        }
        catch (Exception)
        {
            return false;
        }
    }

    // ------------------------------------------------------------ window chrome

    private const int DwmUseImmersiveDarkMode = 20;
    private const int DwmBorderColor = 34;
    private const int DwmCaptionColor = 35;
    private const int DwmTextColor = 36;

    [DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attribute, ref int value, int size);

    /// <summary>
    /// Gives a normal window the app look: system font, grouped background and,
    /// on Windows 11, a title bar tinted to match the content.
    /// </summary>
    public static void Style(Window window, string backgroundKey = "Sd.Bg", string? captionKey = null)
    {
        window.FontFamily = new FontFamily("Segoe UI Variable Text, Segoe UI");
        TextOptions.SetTextFormattingMode(window, TextFormattingMode.Display);
        window.UseLayoutRounding = true;
        window.SetResourceReference(Window.BackgroundProperty, backgroundKey);
        window.SetResourceReference(Window.ForegroundProperty, "Sd.Text");

        void ApplyCaption()
        {
            IntPtr handle = new WindowInteropHelper(window).Handle;
            if (handle == IntPtr.Zero)
            {
                return;
            }

            int dark = IsDark ? 1 : 0;
            DwmSetWindowAttribute(handle, DwmUseImmersiveDarkMode, ref dark, sizeof(int));
            int caption = ColorRef(Color(captionKey ?? backgroundKey));
            DwmSetWindowAttribute(handle, DwmCaptionColor, ref caption, sizeof(int));
            DwmSetWindowAttribute(handle, DwmBorderColor, ref caption, sizeof(int));
            int text = ColorRef(Color("Sd.Text"));
            DwmSetWindowAttribute(handle, DwmTextColor, ref text, sizeof(int));
        }

        window.SourceInitialized += (_, _) => ApplyCaption();
        Changed += ApplyCaption;
        window.Closed += (_, _) => Changed -= ApplyCaption;
    }

    private static int ColorRef(Color color) => color.R | (color.G << 8) | (color.B << 16);
}
