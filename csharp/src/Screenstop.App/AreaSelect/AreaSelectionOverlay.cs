using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Media.Imaging;
using System.Windows.Shapes;
using Screenstop.App.Infrastructure;
using Screenstop.Capture;
using Screenstop.Core.Geometry;
using SkiaSharp;

namespace Screenstop.App.AreaSelect;

/// <summary>
/// Region selection over a frozen frame: dimmed surround, pixel loupe with the
/// colour under the pointer, Shift for a square, Space to move, C to copy the
/// colour.
/// </summary>
internal sealed class AreaSelectionOverlay : Window
{
    private const int MinSelectionPixels = 2;
    private const int LoupePixels = 15;
    private const double LoupeSize = 120;

    private readonly int _originX;
    private readonly int _originY;
    private readonly double _scaleX;
    private readonly double _scaleY;
    private readonly double _widthDip;
    private readonly double _heightDip;
    private readonly SKBitmap _frozen;
    private readonly BitmapSource _frame;

    private readonly Canvas _root;
    private readonly RectangleGeometry _hole = new();
    private readonly Rectangle _selBorder;
    private readonly Line _crossX;
    private readonly Line _crossY;
    private readonly Border _hint;
    private readonly Border _badge;
    private readonly TextBlock _badgeText;
    private readonly Border _loupe;
    private readonly Image _loupeImage;
    private readonly TextBlock _loupeText;
    private readonly Border _loupeColor;

    private Point _anchorDip;
    private Point _currentDip;
    private Point _lastPointer;
    private bool _dragging;

    public bool Confirmed { get; private set; }

    public PixelRect Selected { get; private set; }

    public AreaSelectionOverlay(
        MonitorInfo monitor, double scaleX, double scaleY, SKBitmap frozen, string hint)
    {
        _originX = monitor.PhysicalBounds.X;
        _originY = monitor.PhysicalBounds.Y;
        _scaleX = scaleX;
        _scaleY = scaleY;
        _frozen = frozen;

        var bounds = monitor.PhysicalBounds;
        _widthDip = bounds.Width / scaleX;
        _heightDip = bounds.Height / scaleY;

        var frame = BitmapSource.Create(
            frozen.Width, frozen.Height, 96, 96, PixelFormats.Bgr32, null,
            frozen.GetPixels(), frozen.ByteCount, frozen.RowBytes);
        frame.Freeze();
        _frame = frame;

        // The still is opaque, so the window can be too: no per-pixel alpha
        // compositing while dragging.
        WindowStyle = WindowStyle.None;
        ResizeMode = ResizeMode.NoResize;
        ShowInTaskbar = false;
        Background = Brushes.Black;
        Topmost = true;
        Focusable = true;
        Cursor = Cursors.Cross;
        Title = "ScreenstopAreaSelect";
        FontFamily = new FontFamily("Segoe UI Variable Text, Segoe UI");
        Left = bounds.X / scaleX;
        Top = bounds.Y / scaleY;
        Width = _widthDip;
        Height = _heightDip;

        _root = new Canvas { Width = _widthDip, Height = _heightDip };
        Content = _root;

        var still = new Image { Source = _frame, Width = _widthDip, Height = _heightDip, Stretch = Stretch.Fill };
        RenderOptions.SetBitmapScalingMode(still, BitmapScalingMode.NearestNeighbor);
        _root.Children.Add(still);

        var dimShape = new CombinedGeometry(
            GeometryCombineMode.Exclude,
            new RectangleGeometry(new Rect(0, 0, _widthDip, _heightDip)),
            _hole);
        _root.Children.Add(new System.Windows.Shapes.Path
        {
            Data = dimShape,
            Fill = new SolidColorBrush(Color.FromArgb(105, 0, 0, 0)),
            IsHitTestVisible = false,
        });

        var guide = new SolidColorBrush(Color.FromArgb(150, 255, 255, 255));
        _crossX = new Line { Stroke = guide, StrokeThickness = 1, IsHitTestVisible = false, Visibility = Visibility.Collapsed };
        _crossY = new Line { Stroke = guide, StrokeThickness = 1, IsHitTestVisible = false, Visibility = Visibility.Collapsed };
        _root.Children.Add(_crossX);
        _root.Children.Add(_crossY);

        _selBorder = new Rectangle
        {
            Stroke = Brushes.White,
            StrokeThickness = 1.5,
            Visibility = Visibility.Collapsed,
            IsHitTestVisible = false,
        };
        _root.Children.Add(_selBorder);

        _hint = Capsule(new TextBlock
        {
            Text = hint,
            Foreground = Brushes.White,
            FontSize = 13,
        });
        _root.Children.Add(_hint);
        _hint.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        Canvas.SetLeft(_hint, (_widthDip - _hint.DesiredSize.Width) / 2);
        Canvas.SetTop(_hint, 20);

        _badgeText = new TextBlock { Foreground = Brushes.White, FontSize = 12, FontWeight = FontWeights.SemiBold };
        _badge = Capsule(_badgeText);
        _badge.Visibility = Visibility.Collapsed;
        _root.Children.Add(_badge);

        _loupeImage = new Image { Width = LoupeSize, Height = LoupeSize, Stretch = Stretch.Fill };
        RenderOptions.SetBitmapScalingMode(_loupeImage, BitmapScalingMode.NearestNeighbor);
        _loupeText = new TextBlock
        {
            Foreground = Brushes.White,
            FontSize = 11.5,
            FontFamily = new FontFamily("Cascadia Mono, Consolas"),
            VerticalAlignment = VerticalAlignment.Center,
        };
        _loupeColor = new Border
        {
            Width = 12,
            Height = 12,
            CornerRadius = new CornerRadius(3),
            BorderBrush = Brushes.White,
            BorderThickness = new Thickness(1),
            Margin = new Thickness(0, 0, 6, 0),
        };
        _loupe = BuildLoupe();
        _loupe.Visibility = Visibility.Collapsed;
        _root.Children.Add(_loupe);

        MouseDown += OnMouseDown;
        MouseMove += OnMouseMove;
        MouseUp += OnMouseUp;
        PreviewKeyDown += OnPreviewKeyDown;
    }

    public PixelRect? RunModal()
    {
        ShowDialog();
        return Confirmed ? Selected : null;
    }

    /// <summary>Draws a selection as if dragged (self-test only).</summary>
    internal void Demonstrate(Point from, Point to)
    {
        _anchorDip = from;
        _currentDip = to;
        _hint.Visibility = Visibility.Collapsed;
        UpdateSelectionVisuals();
        UpdatePointerVisuals(to);
    }

    private static Border Capsule(UIElement child) => new()
    {
        Background = new SolidColorBrush(Color.FromArgb(225, 28, 28, 30)),
        CornerRadius = new CornerRadius(15),
        Padding = new Thickness(14, 6, 14, 7),
        IsHitTestVisible = false,
        Child = child,
    };

    private Border BuildLoupe()
    {
        var zoom = new Grid { Width = LoupeSize, Height = LoupeSize };
        zoom.Children.Add(_loupeImage);

        double cell = LoupeSize / LoupePixels;
        zoom.Children.Add(new Rectangle
        {
            Width = cell + 1,
            Height = cell + 1,
            Stroke = Brushes.White,
            StrokeThickness = 1.5,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
        });
        zoom.Clip = new RectangleGeometry(new Rect(0, 0, LoupeSize, LoupeSize), 11, 11);

        var caption = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            HorizontalAlignment = HorizontalAlignment.Center,
            Margin = new Thickness(0, 6, 0, 2),
        };
        caption.Children.Add(_loupeColor);
        caption.Children.Add(_loupeText);

        var stack = new StackPanel();
        stack.Children.Add(zoom);
        stack.Children.Add(caption);

        return new Border
        {
            Background = new SolidColorBrush(Color.FromArgb(235, 28, 28, 30)),
            CornerRadius = new CornerRadius(15),
            Padding = new Thickness(4),
            IsHitTestVisible = false,
            Effect = new DropShadowEffect { BlurRadius = 18, ShadowDepth = 4, Direction = 270, Opacity = 0.4 },
            Child = stack,
        };
    }

    private void OnMouseDown(object sender, MouseButtonEventArgs e)
    {
        if (e.ChangedButton == MouseButton.Right)
        {
            Close();
            return;
        }

        if (e.ChangedButton != MouseButton.Left)
        {
            return;
        }

        _anchorDip = e.GetPosition(this);
        _currentDip = _anchorDip;
        _lastPointer = _anchorDip;
        _dragging = true;
        CaptureMouse();
        _hint.Visibility = Visibility.Collapsed;
        UpdateSelectionVisuals();
        e.Handled = true;
    }

    private void OnMouseMove(object sender, MouseEventArgs e)
    {
        var pointer = e.GetPosition(this);

        if (_dragging)
        {
            if (Keyboard.IsKeyDown(Key.Space))
            {
                // Holding Space slides the whole selection.
                var delta = pointer - _lastPointer;
                _anchorDip += delta;
                _currentDip += delta;
            }
            else if (Keyboard.Modifiers.HasFlag(ModifierKeys.Shift))
            {
                double side = Math.Max(Math.Abs(pointer.X - _anchorDip.X), Math.Abs(pointer.Y - _anchorDip.Y));
                _currentDip = new Point(
                    _anchorDip.X + (side * Math.Sign(pointer.X - _anchorDip.X)),
                    _anchorDip.Y + (side * Math.Sign(pointer.Y - _anchorDip.Y)));
            }
            else
            {
                _currentDip = pointer;
            }

            UpdateSelectionVisuals();
        }

        _lastPointer = pointer;
        UpdatePointerVisuals(pointer);
        e.Handled = true;
    }

    private void OnMouseUp(object sender, MouseButtonEventArgs e)
    {
        if (e.ChangedButton != MouseButton.Left || !_dragging)
        {
            return;
        }

        _dragging = false;
        ReleaseMouseCapture();
        Confirm();
        Close();
    }

    private void Confirm()
    {
        var region = CurrentSelection();
        if (region.Width >= MinSelectionPixels && region.Height >= MinSelectionPixels)
        {
            Selected = region;
            Confirmed = true;
        }
    }

    private void OnPreviewKeyDown(object sender, KeyEventArgs e)
    {
        switch (e.Key)
        {
            case Key.Escape:
                e.Handled = true;
                Close();
                break;
            case Key.Enter:
                if (_dragging)
                {
                    _dragging = false;
                    ReleaseMouseCapture();
                    Confirm();
                }

                e.Handled = true;
                Close();
                break;
            case Key.C when !_dragging:
                e.Handled = true;
                CopyColor();
                break;
        }
    }

    private void CopyColor()
    {
        var (x, y) = PixelAt(_lastPointer);
        string hex = Hex(_frozen.GetPixel(x, y));
        Close();
        try
        {
            ClipboardService.SetText(hex);
            Hud.Show("Colour Copied", hex);
        }
        catch (Exception ex)
        {
            TraceLog.Write($"colour copy failed: {ex.Message}");
        }
    }

    private (int X, int Y) PixelAt(Point dip) => (
        Math.Clamp((int)(dip.X * _scaleX), 0, _frozen.Width - 1),
        Math.Clamp((int)(dip.Y * _scaleY), 0, _frozen.Height - 1));

    private static string Hex(SKColor color) => $"#{color.Red:X2}{color.Green:X2}{color.Blue:X2}";

    private void UpdatePointerVisuals(Point pointer)
    {
        _crossX.Visibility = _crossY.Visibility = _dragging ? Visibility.Collapsed : Visibility.Visible;
        _crossX.X1 = 0;
        _crossX.X2 = _widthDip;
        _crossX.Y1 = _crossX.Y2 = pointer.Y;
        _crossY.Y1 = 0;
        _crossY.Y2 = _heightDip;
        _crossY.X1 = _crossY.X2 = pointer.X;

        var (px, py) = PixelAt(pointer);
        int half = LoupePixels / 2;
        int cropX = Math.Clamp(px - half, 0, Math.Max(0, _frozen.Width - LoupePixels));
        int cropY = Math.Clamp(py - half, 0, Math.Max(0, _frozen.Height - LoupePixels));
        if (_frozen.Width >= LoupePixels && _frozen.Height >= LoupePixels)
        {
            _loupeImage.Source = new CroppedBitmap(_frame, new Int32Rect(cropX, cropY, LoupePixels, LoupePixels));
        }

        var color = _frozen.GetPixel(px, py);
        _loupeColor.Background = new SolidColorBrush(Color.FromRgb(color.Red, color.Green, color.Blue));
        _loupeText.Text = Hex(color);
        _loupe.Visibility = Visibility.Visible;

        double boxWidth = LoupeSize + 8;
        double boxHeight = LoupeSize + 34;
        double left = pointer.X + 22;
        double top = pointer.Y + 22;
        if (left + boxWidth > _widthDip)
        {
            left = pointer.X - 22 - boxWidth;
        }

        if (top + boxHeight > _heightDip)
        {
            top = pointer.Y - 22 - boxHeight;
        }

        Canvas.SetLeft(_loupe, left);
        Canvas.SetTop(_loupe, top);
    }

    private PixelRect CurrentSelection()
    {
        int ax = (int)Math.Round(_anchorDip.X * _scaleX) + _originX;
        int ay = (int)Math.Round(_anchorDip.Y * _scaleY) + _originY;
        int cx = (int)Math.Round(_currentDip.X * _scaleX) + _originX;
        int cy = (int)Math.Round(_currentDip.Y * _scaleY) + _originY;
        return PixelRect.FromMinMax(Math.Min(ax, cx), Math.Min(ay, cy), Math.Max(ax, cx), Math.Max(ay, cy));
    }

    private void UpdateSelectionVisuals()
    {
        var region = CurrentSelection();

        double leftDip = (region.X - _originX) / _scaleX;
        double topDip = (region.Y - _originY) / _scaleY;
        double widthDip = region.Width / _scaleX;
        double heightDip = region.Height / _scaleY;

        _hole.Rect = new Rect(leftDip, topDip, widthDip, heightDip);

        _selBorder.Width = widthDip + 2;
        _selBorder.Height = heightDip + 2;
        Canvas.SetLeft(_selBorder, leftDip - 1);
        Canvas.SetTop(_selBorder, topDip - 1);
        _selBorder.Visibility = Visibility.Visible;

        _badgeText.Text = $"{region.Width} \u00D7 {region.Height}";
        _badge.Visibility = Visibility.Visible;
        _badge.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        double badgeY = topDip + heightDip + 8;
        if (badgeY + _badge.DesiredSize.Height > _heightDip)
        {
            badgeY = topDip - _badge.DesiredSize.Height - 8;
        }

        Canvas.SetLeft(_badge, Math.Max(0, leftDip + ((widthDip - _badge.DesiredSize.Width) / 2)));
        Canvas.SetTop(_badge, Math.Max(0, badgeY));
    }
}
