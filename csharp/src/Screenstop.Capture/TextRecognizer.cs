using System.Runtime.InteropServices.WindowsRuntime;
using SkiaSharp;
using Windows.Graphics.Imaging;
using Windows.Media.Ocr;

namespace Screenstop.Capture;

/// <summary>
/// "Capture Text" (mac parity) on top of the OCR engine that ships with
/// Windows. Everything stays on the machine.
/// </summary>
public static class TextRecognizer
{
    public static async Task<string> RecognizeAsync(SKBitmap bitmap)
    {
        ArgumentNullException.ThrowIfNull(bitmap);

        var engine = OcrEngine.TryCreateFromUserProfileLanguages()
            ?? throw new InvalidOperationException("Windows has no OCR language installed for your profile.");

        int longest = Math.Max(bitmap.Width, bitmap.Height);

        // Screen text is small; doubling modest crops reads noticeably better.
        double scale = longest < 1200 ? 2 : 1;
        scale = Math.Min(scale, (double)OcrEngine.MaxImageDimension / longest);
        int width = Math.Max(1, (int)Math.Round(bitmap.Width * scale));
        int height = Math.Max(1, (int)Math.Round(bitmap.Height * scale));

        using var working = new SKBitmap(new SKImageInfo(width, height, SKColorType.Bgra8888, SKAlphaType.Premul));
        using (var canvas = new SKCanvas(working))
        using (var paint = new SKPaint { FilterQuality = SKFilterQuality.High })
        {
            canvas.Clear(SKColors.White);
            canvas.DrawBitmap(bitmap, new SKRect(0, 0, width, height), paint);
        }

        using var software = SoftwareBitmap.CreateCopyFromBuffer(
            working.Bytes.AsBuffer(), BitmapPixelFormat.Bgra8, width, height, BitmapAlphaMode.Premultiplied);
        var result = await engine.RecognizeAsync(software);
        return string.Join(Environment.NewLine, result.Lines.Select(line => line.Text));
    }
}
