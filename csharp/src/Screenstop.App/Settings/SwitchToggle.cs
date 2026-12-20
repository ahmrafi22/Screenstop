using System.Windows.Controls;

namespace Screenstop.App.Settings;

/// iOS-style sliding switch. A CheckBox, so it keeps keyboard focus and the
/// usual checked events; the look lives in the Sd.Switch style.
internal sealed class SwitchToggle : CheckBox
{
    public SwitchToggle() => SetResourceReference(StyleProperty, "Sd.Switch");
}
