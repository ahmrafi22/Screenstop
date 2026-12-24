using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Media.Imaging;
using Screenstop.App.Infrastructure;
using Screenstop.Capture;
using Screenstop.Core.Settings;

namespace Screenstop.App.Pin;

/// <summary>
/// A screenshot floating above every other window, for keeping a reference in
/// sight. Drag to move, scroll to resize, Ctrl+scroll for opacity,
/// double-click or Esc to close, right-click for more.
/// </summary>
internal sealed class PinWindow : Window
{
    private const double ShadowPadding = 16;
    private static readonly List<PinWindow> Open = new();

    private readonly BitmapSource _image;
    private readonly double _baseWidth;
    private readonly double _baseHeight;
    private readonly Button _closeButton;
    private double _zoom = 1;

    private PinWindow(BitmapSource image, double dipScale, double maxWidth, double maxHeight)
    {
        _image = image;

        double width = image.PixelWidth / dipScale;
        double height = image.PixelHeight / dipScale;
        double fit = Math.Min(1, Math.Min(maxWidth / width, maxHeight / height));
        _baseWidth = width;
        _baseHeight = height;
        _zoom = fit;

        WindowStyle = WindowStyle.None;
        AllowsTransparency = true;
        Background = Brushes.Transparent;
        Topmost = true;
        ShowInTaskbar = false;
        ResizeMode = ResizeMode.NoResize;
        Title = "ScreenstopPin";

        var picture = new Image { Source = image, Stretch = Stretch.Fill };
        RenderOptions.SetBitmapScalingMode(picture, BitmapScalingMode.HighQuality);

        _closeButton = new Button
        {
            Width = 24,
            Height = 24,
            Margin = new Thickness(6),
            HorizontalAlignment = HorizontalAlignment.Left,
            VerticalAlignment = VerticalAlignment.Top,
            Focusable = false,
            Cursor = Cursors.Hand,
            Visibility = Visibility.Collapsed,
            Template = CircleTemplate(),
            ToolTip = "Close (Esc)",
            Content = new TextBlock
            {
                Text = "\uE711",
                FontFamily = new FontFamily("Segoe Fluent Icons, Segoe MDL2 Assets"),
                FontSize = 9,
                Foreground = Brushes.White,
            },
        };
        _closeButton.Click += (_, _) => Close();

        var surface = new Grid();
        surface.Children.Add(picture);
        surface.Children.Add(new Border
        {
            BorderBrush = new SolidColorBrush(Color.FromArgb(70, 255, 255, 255)),
            BorderThickness = new Thickness(1),
            IsHitTestVisible = false,
        });
        surface.Children.Add(_closeButton);

        Content = new Border
        {
            Margin = new Thickness(ShadowPadding),
            Effect = new DropShadowEffect { BlurRadius = 24, ShadowDepth = 6, Direction = 270, Opacity = 0.4 },
            Child = surface,
        };

        ApplyZoom();

        MouseEnter += (_, _) => _closeButton.Visibility = Visibility.Visible;
        MouseLeave += (_, _) => _closeButton.Visibility = Visibility.Collapsed;
        MouseLeftButtonDown += (_, e) =>
        {
            if (e.ClickCount >= 2)
            {
                Close();
                return;
            }

            DragMove();
        };
        MouseWheel += OnWheel;
        KeyDown += (_, e) =>
        {
            if (e.Key == Key.Escape)
            {
                Close();
            }
            else if (e.Key == Key.C && Keyboard.Modifiers.HasFlag(ModifierKeys.Control))
            {
                Copy();
            }
        };
        ContextMenu = BuildMenu();
        Closed += (_, _) => Open.Remove(this);
    }

    public static void Show(BitmapSource image, MonitorInfo? monitor = null)
    {
        monitor ??= MonitorEnumerator.GetFocusedMonitor();
        var (scaleX, scaleY) = monitor is null ? (1.0, 1.0) : MonitorGeometry.GetScale(monitor);
        double screenWidth = monitor is null ? SystemParameters.PrimaryScreenWidth : monitor.PhysicalBounds.Width / scaleX;
        double screenHeight = monitor is null ? SystemParameters.PrimaryScreenHeight : monitor.PhysicalBounds.Height / scaleY;
        double originX = monitor is null ? 0 : monitor.PhysicalBounds.X / scaleX;
        double originY = monitor is null ? 0 : monitor.PhysicalBounds.Y / scaleY;

        var pin = new PinWindow(image, scaleX, screenWidth * 0.6, screenHeight * 0.6);

        // Cascade so a second pin does not hide the first.
        double step = (Open.Count % 6) * 24;
        pin.Left = originX + ((screenWidth - pin.Width) / 2) + step;
        pin.Top = originY + ((screenHeight - pin.Height) / 2) + step;
        Open.Add(pin);
        pin.Show();

        if (!SettingsStore.Load().IncludeAppWindowsInCaptures)
        {
            DisplayAffinity.ExcludeFromCapture(new WindowInteropHelper(pin).Handle);
        }

        pin.Activate();
    }

    public static void CloseAll()
    {
        foreach (var pin in Open.ToList())
        {
            pin.Close();
        }
    }

    private void ApplyZoom()
    {
        Width = Math.Max(48, _baseWidth * _zoom) + (2 * ShadowPadding);
        Height = Math.Max(48, _baseHeight * _zoom) + (2 * ShadowPadding);
    }

    private void OnWheel(object sender, MouseWheelEventArgs e)
    {
        if (Keyboard.Modifiers.HasFlag(ModifierKeys.Control))
        {
            Opacity = Math.Clamp(Opacity + (e.Delta > 0 ? 0.1 : -0.1), 0.2, 1);
        }
        else
        {
            double centerX = Left + (Width / 2);
            double centerY = Top + (Height / 2);
            _zoom = Math.Clamp(_zoom * (e.Delta > 0 ? 1.1 : 1 / 1.1), 0.1, 4);
            ApplyZoom();
            Left = centerX - (Width / 2);
            Top = centerY - (Height / 2);
        }

        e.Handled = true;
    }

    private ContextMenu BuildMenu()
    {
        var menu = new ContextMenu();

        void Add(string header, string gesture, Action action)
        {
            var item = new MenuItem { Header = header, InputGestureText = gesture };
            item.Click += (_, _) => action();
            menu.Items.Add(item);
        }

        Add("Copy", "Ctrl+C", Copy);
        Add("Save As\u2026", string.Empty, Save);
        Add("Actual Size", string.Empty, () =>
        {
            _zoom = 1;
            ApplyZoom();
        });
        menu.Items.Add(new Separator());
        Add("Close", "Esc", Close);
        Add("Close All Pins", string.Empty, CloseAll);
        return menu;
    }

    private void Copy()
    {
        try
        {
            Clipboard.SetImage(_image);
            Hud.Show("Copied");
        }
        catch (Exception ex)
        {
            TraceLog.Write($"pin copy failed: {ex.Message}");
        }
    }

    private void Save()
    {
        var dialog = new Microsoft.Win32.SaveFileDialog
        {
            Title = "Save pinned image",
            Filter = "PNG image|*.png",
            FileName = $"screenstop-{DateTime.Now:yyyyMMdd-HHmmss}.png",
        };
        if (dialog.ShowDialog(this) != true)
        {
            return;
        }

        try
        {
            var encoder = new PngBitmapEncoder();
            encoder.Frames.Add(BitmapFrame.Create(_image));
            using var stream = File.Create(dialog.FileName);
            encoder.Save(stream);
        }
        catch (Exception ex)
        {
            MessageBox.Show(this, $"Could not save: {ex.Message}", "Screenstop", MessageBoxButton.OK, MessageBoxImage.Warning);
        }
    }

    private static ControlTemplate CircleTemplate()
    {
        var border = new FrameworkElementFactory(typeof(Border));
        border.SetValue(Border.CornerRadiusProperty, new CornerRadius(12));
        border.SetValue(Border.BackgroundProperty, new SolidColorBrush(Color.FromArgb(190, 28, 28, 30)));
        var presenter = new FrameworkElementFactory(typeof(ContentPresenter));
        presenter.SetValue(ContentPresenter.HorizontalAlignmentProperty, HorizontalAlignment.Center);
        presenter.SetValue(ContentPresenter.VerticalAlignmentProperty, VerticalAlignment.Center);
        border.AppendChild(presenter);
        return new ControlTemplate(typeof(Button)) { VisualTree = border };
    }
}
