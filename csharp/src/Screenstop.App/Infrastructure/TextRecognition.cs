using Screenstop.Capture;

namespace Screenstop.App.Infrastructure;

/// <summary>Puts recognized text on the clipboard and says so.</summary>
internal static class TextRecognition
{
    /// <summary>Returns true when there was text to copy.</summary>
    public static bool Deliver(string text)
    {
        if (string.IsNullOrWhiteSpace(text))
        {
            Hud.Show("No Text Found", "Try a larger or sharper area.");
            return false;
        }

        ClipboardService.SetText(text);
        string firstLine = text.Split('\n')[0].Trim();
        Hud.Show("Text Copied", firstLine);
        return true;
    }
}
