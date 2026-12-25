using Screenstop.Capture;
using Screenstop.Core.Geometry;
using SkiaSharp;

namespace Screenstop.App.AreaSelect;

internal static class AreaSelectionController
{
    /// <summary>
    /// Shows the selection UI over a still of the monitor, so what is selected
    /// is exactly what gets cropped.
    /// </summary>
    public static PixelRect? Pick(MonitorInfo monitor, SKBitmap frozen, string hint)
    {
        var (scaleX, scaleY) = MonitorGeometry.GetScale(monitor);
        var overlay = new AreaSelectionOverlay(monitor, scaleX, scaleY, frozen, hint);
        return overlay.RunModal();
    }
}
