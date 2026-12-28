pragma ComponentBehavior: Bound
import Cords
import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: panel
    required property Controller desktop
    readonly property string scope: JSON.stringify([desktop.state.account, desktop.state.server])
    readonly property var groups: desktop.state.categories || []
    readonly property var options: [{id: "", name: "Ungrouped", routes: desktop.state.looseChannels || []}, ...groups]
    property string selected: ""
    property string channel: ""
    property var labelRevision: null
    readonly property bool outdated: labelRevision !== null && labelRevision !== desktop.state.categoryRevision
    onSelectedChanged: if (label) label.clear()
    readonly property int position: options.findIndex(g => g.id === selected)
    readonly property var current: options[position] || options[0]
    readonly property var routes: current.routes || []
    readonly property int index: routes.indexOf(channel)
    readonly property bool ready: !!desktop.state.canOrganize && !!desktop.state.connected && !desktop.busy
    spacing: 8
    onScopeChanged: reset()
    onPositionChanged: if (position < 0) reset()
    function reset() {
        selected = "";
        channel = "";
        if (label) label.clear();
    }
    function change(action, group, value, before) {
        if (ready) desktop.organize(desktop.state.categoryRevision, action, group, value || "", before || "");
    }
    CordsLabel { text: "Channel organization"; font.pixelSize: Theme.headingSize }
    CordsLabel {
        Layout.fillWidth: true
        color: Theme.secondary
        text: "Categories organize the shared list. Moving a channel keeps its permissions and encryption. Favorites and collapsed groups are private."
    }
    RowLayout {
        Layout.fillWidth: true
        CordsField {
            id: label
            objectName: "categoryName"
            Layout.fillWidth: true
            maximumLength: 60
            onTextChanged: {
                if (!text) panel.labelRevision = null;
                else if (panel.labelRevision === null) panel.labelRevision = panel.desktop.state.categoryRevision;
            }
            placeholderText: "New category name"
            Accessible.name: placeholderText
        }
        CordsButton {
            text: "Create"
            objectName: "createCategory"
            enabled: panel.ready && !panel.outdated && !!label.text.trim()
            onClicked: { panel.change("create", "", label.text.trim()); label.clear(); }
        }
        CordsButton {
            text: "Rename"
            enabled: panel.ready && !panel.outdated && !!panel.selected && !!label.text.trim()
            onClicked: { panel.change("rename", panel.selected, label.text.trim()); label.clear(); }
        }
    }
    RowLayout {
        visible: panel.outdated
        Layout.fillWidth: true
        CordsLabel {
            text: "The category list changed. Review the current names before applying your edit."
            color: Theme.warning
            Layout.fillWidth: true
        }
        CordsButton {
            text: "Keep my edit"
            onClicked: panel.labelRevision = panel.desktop.state.categoryRevision
        }
    }
    RowLayout {
        Layout.fillWidth: true
        CordsComboBox {
            objectName: "categoryChoice"
            Layout.fillWidth: true
            model: panel.options.map(g => g.name)
            currentIndex: panel.position
            Accessible.name: "Category"
            onActivated: i => { panel.selected = panel.options[i].id; panel.channel = ""; }
        }
        CordsButton {
            text: "Up"
            Accessible.name: "Move category up"
            enabled: panel.ready && panel.position > 1
            onClicked: panel.change("order", panel.selected, "", panel.options[panel.position - 1].id)
        }
        CordsButton {
            text: "Down"
            Accessible.name: "Move category down"
            enabled: panel.ready && panel.position > 0 && panel.position < panel.groups.length
            onClicked: panel.change("order", panel.selected, "", panel.options[panel.position + 2]?.id)
        }
        CordsButton {
            text: "Remove…"
            enabled: panel.ready && !!panel.selected
            onClicked: { removeGroup.target = panel.selected; removeGroup.revision = panel.desktop.state.categoryRevision; removeGroup.open(); }
        }
    }
    CordsLabel {
        visible: !panel.routes.length
        text: "No readable channels in this group"
        color: Theme.secondary
    }
    RowLayout {
        visible: !!panel.routes.length
        Layout.fillWidth: true
        CordsComboBox {
            objectName: "organizedChannel"
            Layout.fillWidth: true
            model: !panel.visible ? [] : panel.routes.map((id, i) => (i + 1) + ". #" + (panel.desktop.channels.get(panel.desktop.channels.indexOf(id)).name || ""))
            currentIndex: panel.index
            displayText: panel.index < 0 ? "Choose a channel" : currentText
            Accessible.name: "Channel in this category"
            onActivated: i => panel.channel = panel.routes[i]
        }
        CordsButton {
            text: "Up"
            Accessible.name: "Move channel up"
            enabled: panel.ready && panel.index > 0
            onClicked: panel.change("move", panel.selected, panel.channel, panel.routes[panel.index - 1])
        }
        CordsButton {
            text: "Down"
            Accessible.name: "Move channel down"
            enabled: panel.ready && panel.index >= 0 && panel.index + 1 < panel.routes.length
            onClicked: panel.change("move", panel.selected, panel.channel, panel.routes[panel.index + 2])
        }
    }
    RowLayout {
        visible: panel.index >= 0 && !!panel.groups.length
        Layout.fillWidth: true
        CordsComboBox {
            id: destination
            property string target: ""
            Layout.fillWidth: true
            model: panel.options.map(g => g.name)
            currentIndex: panel.options.findIndex(g => g.id === target)
            Accessible.name: "Destination category"
            onActivated: i => target = panel.options[i].id
        }
        CordsButton {
            text: "Move channel"
            objectName: "moveToCategory"
            enabled: panel.ready && destination.currentIndex >= 0 && panel.selected !== destination.target
            onClicked: { panel.change("move", destination.target, panel.channel); panel.selected = destination.target; }
        }
    }
    CordsDialog {
        id: removeGroup
        property string target
        property var revision
        title: "Remove category?"
        ColumnLayout {
            width: parent.width
            CordsLabel {
                Layout.fillWidth: true
                text: "All channels in this category will move to Ungrouped. Their messages and access rules will stay intact."
            }
            RowLayout {
                CordsButton { text: "Cancel"; onClicked: removeGroup.close() }
                CordsButton {
                    text: "Remove category"
                    enabled: panel.ready && panel.selected === removeGroup.target && panel.desktop.state.categoryRevision === removeGroup.revision
                    onClicked: { panel.change("remove", removeGroup.target); removeGroup.close(); }
                }
            }
        }
    }
}
