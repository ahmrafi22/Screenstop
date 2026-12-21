using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Media.Effects;
using System.Windows.Threading;
using Screenstop.Capture;
using Screenstop.Core.Settings;

namespace Screenstop.App.Infrastructure;

/// <summary>
/// The small capsule that confirms an action ("Copied", "Text Copied") at the
/// top of the screen, like an iOS banner. Never takes focus or clicks.
/// </summary>
internal sealed class Hud : Window
{
    private static Hud? _current;

    private readonly TextBlock _title = new()
    {
        Foreground = Brushes.White,
        FontSize = 13,
        FontWeight = FontWeights.SemiBold,
    };

    private readonly TextBlock _detail = new()
    {
        Foreground = new SolidColorBrush(Color.FromArgb(170, 255, 255, 255)),
        FontSize = 11.5,
        TextTrimming = TextTrimming.CharacterEllipsis,
        MaxWidth = 300,
    };

    private readonly Border _capsule;
    private readonly DispatcherTimer _timer;

    private Hud()
    {
        WindowStyle = WindowStyle.None;
        AllowsTransparency = true;
        Background = Brushes.Transparent;
        Topmost = true;
        ShowInTaskbar = false;
        ShowActivated = false;
        Focusable = false;
        IsHitTestVisible = false;
        SizeToContent = SizeToContent.WidthAndHeight;
        FontFamily = new FontFamily("Segoe UI Variable Text, Segoe UI");
        Title = "ScreenstopHud";

        var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        text.Children.Add(_title);
        text.Children.Add(_detail);

        var row = new StackPanel { Orientation = Orientation.Horizontal };
        row.Children.Add(new Border
        {
            Width = 24,
            Height = 24,
            CornerRadius = new CornerRadius(12),
            Background = new SolidColorBrush(Color.FromRgb(0x30, 0xD1, 0x58)),
            Margin = new Thickness(0, 0, 10, 0),
            Child = new TextBlock
            {
                Text = "\uE73E",
                FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"),
                FontSize = 12,
                Foreground = Brushes.White,
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Center,
            },
        });
        row.Children.Add(text);

        _capsule = new Border
        {
            Margin = new Thickness(20),
            Padding = new Thickness(10, 8, 18, 8),
            CornerRadius = new CornerRadius(22),
            MinHeight = 44,
            Background = new SolidColorBrush(Color.FromArgb(238, 28, 28, 30)),
            Effect = new DropShadowEffect { BlurRadius = 20, ShadowDepth = 5, Direction = 270, Opacity = 0.3 },
            Child = row,
        };
        Content = _capsule;

        _timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1.6) };
        _timer.Tick += (_, _) =>
        {
            _timer.Stop();
            var fade = new DoubleAnimation(0, TimeSpan.FromSeconds(0.22));
            fade.Completed += (_, _) =>
            {
                if (!_timer.IsEnabled)
                {
                    Hide();
                }
            };
            _capsule.BeginAnimation(OpacityProperty, fade);
        };
        SizeChanged += (_, _) => Reposition();
    }

    /// <summary>Shows a confirmation. Safe to call from any thread.</summary>
    public static void Show(string title, string? detail = null)
    {
        var app = Application.Current;
        if (app is null)
        {
            return;
        }

        if (!app.Dispatcher.CheckAccess())
        {
            app.Dispatcher.BeginInvoke(() => Show(title, detail));
            return;
        }

        _current ??= new Hud();
        _current.Present(title, detail);
    }

    private void Present(string title, string? detail)
    {
        _title.Text = title;
        _detail.Text = detail ?? string.Empty;
        _detail.Visibility = string.IsNullOrEmpty(detail) ? Visibility.Collapsed : Visibility.Visible;

        _timer.Stop();
        Show();

        var handle = new WindowInteropHelper(this).Handle;
        if (!SettingsStore.Load().IncludeAppWindowsInCaptures)
        {
            DisplayAffinity.ExcludeFromCapture(handle);
        }

        Reposition();
        _capsule.BeginAnimation(OpacityProperty, new DoubleAnimation(0, 1, TimeSpan.FromSeconds(0.16)));
        _timer.Start();
    }

    private void Reposition()
    {
        var monitor = MonitorEnumerator.GetFocusedMonitor();
        if (monitor is null)
        {
            return;
        }

        var (scaleX, scaleY) = MonitorGeometry.GetScale(monitor);
        var bounds = monitor.PhysicalBounds;
        Left = (bounds.X / scaleX) + (((bounds.Width / scaleX) - ActualWidth) / 2);
        Top = (bounds.Y / scaleY) + 18;
    }
}
