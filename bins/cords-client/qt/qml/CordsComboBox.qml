pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic

ComboBox {
    id: control
    focusPolicy: Qt.StrongFocus
    implicitHeight: Theme.controlHeight
    font.pixelSize: Theme.bodySize
    palette.dark: Theme.secondary
    palette.text: Theme.text
    palette.buttonText: Theme.text
    palette.windowText: Theme.text
    palette.base: Theme.rail
    palette.window: Theme.navigation
    palette.button: Theme.elevated
    palette.highlight: Theme.selected
    palette.highlightedText: Theme.text
    delegate: ItemDelegate {
        id: option
        required property int index
        width: control.popup.width
        implicitHeight: Theme.controlHeight
        text: control.textAt(index)
        font: control.font
        enabled: control.enabled
        hoverEnabled: true
        highlighted: control.highlightedIndex === index

        contentItem: Text {
            text: option.text
            textFormat: Text.PlainText
            font: option.font
            color: option.enabled ? Theme.text : Theme.muted
            verticalAlignment: Text.AlignVCenter
            elide: Text.ElideRight
        }
        background: Rectangle {
            color: option.enabled && (option.highlighted || option.index === control.currentIndex)
                   ? Theme.selected : option.enabled && option.hovered ? Theme.hover : Theme.elevated
            border.color: Theme.focus
            border.width: option.enabled && (option.highlighted || option.visualFocus) ? 2 : 0
        }
    }
    background: Rectangle {
        color: control.hovered ? Theme.hover : Theme.rail
        radius: Theme.radius
        border.color: control.visualFocus ? Theme.focus : Theme.border
        border.width: control.visualFocus ? 2 : 1
    }
}
