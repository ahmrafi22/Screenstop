using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;

namespace Screenstop.App.Controls;

/// <summary>
/// A titled inspector group whose body can collapse behind a chevron, with an
/// optional action in the header slot. Matches the disclosure sections in the
/// iOS inspector: a 38px header, a hairline divider beneath, and a short
/// collapse transition that is skipped when animation is turned off in Windows.
/// </summary>
internal sealed class InspectorSection : ContentControl
{
    private readonly ContentControl _body = new();
    private readonly RotateTransform _chevron = new();
    private readonly Grid _header = new();
    private FrameworkElement? _accessory;
    private bool _expanded = true;

    /// <summary>The section heading, e.g. "Camera".</summary>
    public string Title { get; }

    public InspectorSection(string title, object content)
    {
        Title = title;

        var root = new StackPanel();

        _header.Height = 36;
        _header.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        _header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        _header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var titleText = new TextBlock
        {
            Text = title,
            FontSize = 13,
            FontWeight = FontWeights.SemiBold,
            HorizontalAlignment = HorizontalAlignment.Left,
        };
        titleText.SetResourceReference(TextBlock.ForegroundProperty, "Sd.Text");

        var titleButton = new Button
        {
            Content = titleText,
            Background = Brushes.Transparent,
            Padding = new Thickness(0),
            HorizontalContentAlignment = HorizontalAlignment.Left,
            Cursor = Cursors.Hand,
            Focusable = false,
            Template = PlainButton(),
        };
        titleButton.Click += (_, _) => SetExpanded(!_expanded);

        var chevron = new System.Windows.Shapes.Path
        {
            Data = Geometry.Parse("M0,0 L4,4 L8,0"),
            StrokeThickness = 1.6,
            StrokeStartLineCap = PenLineCap.Round,
            StrokeEndLineCap = PenLineCap.Round,
            StrokeLineJoin = PenLineJoin.Round,
            Width = 8,
            Height = 5,
            RenderTransformOrigin = new Point(0.5, 0.5),
            RenderTransform = _chevron,
        };
        chevron.SetResourceReference(System.Windows.Shapes.Shape.StrokeProperty, "Sd.TextMuted");

        var chevronButton = new Button
        {
            Content = chevron,
            Background = Brushes.Transparent,
            Padding = new Thickness(8),
            Cursor = Cursors.Hand,
            Focusable = false,
            Template = PlainButton(),
        };
        chevronButton.Click += (_, _) => SetExpanded(!_expanded);

        Grid.SetColumn(titleButton, 0);
        Grid.SetColumn(chevronButton, 2);
        _header.Children.Add(titleButton);
        _header.Children.Add(chevronButton);

        _body.Content = content;
        _body.Margin = new Thickness(0, 0, 0, 8);

        root.Children.Add(_header);
        root.Children.Add(_body);

        // Grouped-inset card, as in iOS Settings.
        var card = new Border
        {
            CornerRadius = new CornerRadius(12),
            Padding = new Thickness(12, 2, 10, 2),
            Margin = new Thickness(0, 0, 0, 10),
            Child = root,
        };
        card.SetResourceReference(Border.BackgroundProperty, "Sd.BgRaised");

        Content = card;
    }

    private static ControlTemplate PlainButton()
    {
        var border = new FrameworkElementFactory(typeof(Border));
        border.SetValue(Border.BackgroundProperty, Brushes.Transparent);
        border.SetValue(Border.PaddingProperty, new TemplateBindingExtension(Control.PaddingProperty));
        var presenter = new FrameworkElementFactory(typeof(ContentPresenter));
        presenter.SetValue(VerticalAlignmentProperty, VerticalAlignment.Center);
        border.AppendChild(presenter);
        return new ControlTemplate(typeof(Button)) { VisualTree = border };
    }

    /// <summary>
    /// Optional control pinned to the right of the header, between the title and
    /// the chevron.
    /// </summary>
    public FrameworkElement? Accessory
    {
        get => _accessory;
        set
        {
            if (_accessory is not null)
            {
                _header.Children.Remove(_accessory);
                Grid.SetColumn(_accessory, 0);
            }

            _accessory = value;
            if (value is null)
            {
                return;
            }

            value.Margin = new Thickness(0, 0, 2, 0);
            value.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(value, 1);
            _header.Children.Add(value);
        }
    }

    /// <summary>Raised after the body is expanded or collapsed.</summary>
    public event EventHandler? ExpandedChanged;

    /// <summary>Whether the section body is currently visible.</summary>
    public bool IsExpanded
    {
        get => _expanded;
        set => SetExpanded(value);
    }

    private void SetExpanded(bool expanded)
    {
        if (_expanded == expanded)
        {
            return;
        }

        _expanded = expanded;
        var duration = SystemParameters.ClientAreaAnimation
            ? TimeSpan.FromSeconds(0.18)
            : TimeSpan.Zero;

        if (expanded)
        {
            _body.Visibility = Visibility.Visible;
            _body.BeginAnimation(OpacityProperty, new DoubleAnimation(_body.Opacity, 1, duration)
            {
                EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut },
            });
        }
        else
        {
            var fade = new DoubleAnimation(_body.Opacity, 0, duration);
            fade.Completed += (_, _) => _body.Visibility = Visibility.Collapsed;
            _body.BeginAnimation(OpacityProperty, fade);
        }

        _chevron.BeginAnimation(RotateTransform.AngleProperty, new DoubleAnimation(expanded ? -90 : 0, duration)
        {
            EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut },
        });

        ExpandedChanged?.Invoke(this, EventArgs.Empty);
    }
}
