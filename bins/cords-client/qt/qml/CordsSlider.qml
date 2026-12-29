import QtQuick
import QtQuick.Controls.Basic

Slider {
    focusPolicy: Qt.StrongFocus
    palette.dark: Theme.accent
    palette.midlight: Theme.controlBorder
    palette.mid: Theme.secondary
    palette.highlight: Theme.focus
    palette.window: visualFocus ? Theme.input : Theme.text
    palette.light: Theme.selected
}
