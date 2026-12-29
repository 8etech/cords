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
    readonly property bool modalOpen: removeGroup.visible
    readonly property var choices: options.map((g, i) => i === 0 ? g.name : i + ". " + g.name)
    property string selected: ""
    property string channel: ""
    property var labelRevision: null
    property var pending: null
    Connections {
        target: panel.desktop
        function onStateChanged() {
            if (!panel.pending || panel.desktop.busy) return;
            const submitted = panel.pending;
            panel.pending = null;
            if (panel.desktop.state.error || panel.scope !== submitted.scope
                || panel.desktop.state.categoryRevision !== submitted.revision + 1) return;
            if (submitted.action === "move") {
                const target = panel.options.find(g => g.id === submitted.group);
                if (target && target.routes.includes(submitted.value)) {
                    panel.selected = submitted.group;
                    panel.channel = submitted.value;
                }
            } else if (submitted.action === "create" || submitted.action === "rename") {
                if (label.text.trim() === submitted.value) label.clear();
            }
        }
    }
    readonly property bool outdated: labelRevision !== null && labelRevision !== desktop.state.categoryRevision
    onSelectedChanged: {
        if (label) label.clear();
        channel = "";
        if (destination) destination.target = "";
    }
    onVisibleChanged: if (!visible && removeGroup) removeGroup.close()
    readonly property int position: options.findIndex(g => g.id === selected)
    readonly property var current: options[position] || options[0]
    readonly property var routes: current.routes || []
    readonly property int index: routes.indexOf(channel)
    readonly property bool ready: !!desktop.state.canOrganize && !!desktop.state.connected && !desktop.busy
    spacing: 8
    onScopeChanged: {
        if (removeGroup) removeGroup.close();
        reset();
    }
    // Do not mutate selected from its own position binding. A model
    // refresh can briefly remove a row before the new snapshot settles.
    onPositionChanged: if (position < 0) Qt.callLater(checkSelection)
    function checkSelection() {
        if (position < 0) reset();
    }
    function reset() {
        pending = null;
        selected = "";
        channel = "";
        if (label) label.clear();
    }
    function channelLabel(id, i) {
        const row = desktop.channels.get(desktop.channels.indexOf(id));
        return (i + 1) + ". #" + (row.name || "") + (row.mode === "public" ? " · Public" : " · Encrypted");
    }
    function change(action, group, value, before) {
        if (!ready) return;
        pending = { scope, action, group, value, revision: desktop.state.categoryRevision };
        desktop.organize(pending.revision, action, group, value || "", before || "");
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
            placeholderText: panel.selected ? "New name for " + panel.current.name : "New category name"
            onAccepted: {
                const action = panel.selected ? renameCategory : createCategory;
                if (action.enabled) action.click();
            }
            Accessible.name: placeholderText
        }
        CordsButton {
            text: "Create"
            id: createCategory
            objectName: "createCategory"
            enabled: panel.ready && !panel.outdated && !!label.text.trim()
            onClicked: panel.change("create", "", label.text.trim())
        }
        CordsButton {
            id: renameCategory
            text: "Rename"
            Accessible.name: "Rename " + panel.current.name
            enabled: panel.ready && !panel.outdated && !!panel.selected && !!label.text.trim() && label.text.trim() !== panel.current.name
            onClicked: panel.change("rename", panel.selected, label.text.trim())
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
            model: panel.choices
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
            id: removeButton
            objectName: "removeCategory"
            text: "Remove…"
            Accessible.name: "Remove " + panel.current.name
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
            model: !panel.visible ? [] : panel.routes.map((id, i) => panel.channelLabel(id, i))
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
            objectName: "categoryDestination"
            property string target: ""
            Layout.fillWidth: true
            model: panel.choices
            currentIndex: panel.options.findIndex(g => g.id === target)
            Accessible.name: "Destination category"
            onActivated: i => target = panel.options[i].id
        }
        CordsButton {
            text: "Move channel"
            objectName: "moveToCategory"
            enabled: panel.ready && panel.index >= 0 && panel.options.some(g => g.id === destination.target) && panel.selected !== destination.target
            Accessible.name: "Move " + panel.channelLabel(panel.channel, panel.index) + " to " + destination.displayText
            onClicked: panel.change("move", destination.target, panel.channel)
        }
    }
    CordsDialog {
        id: removeGroup
        property string target
        property var revision
        objectName: "removeCategoryDialog"
        property string originalName
        title: "Remove category?"
        onOpened: { originalName = panel.current.name; cancelRemoval.forceActiveFocus(Qt.TabFocusReason); }
        onClosed: if (removeButton.visible && removeButton.enabled) removeButton.forceActiveFocus(Qt.TabFocusReason)
        ColumnLayout {
            width: parent.width
            CordsLabel {
                Layout.fillWidth: true
                text: panel.desktop.state.categoryRevision !== removeGroup.revision
                    ? "The category list changed. Cancel and review it before removing a category."
                    : "All channels in “" + removeGroup.originalName + "” will move to Ungrouped. Their messages and access rules will stay intact."
            }
            RowLayout {
                CordsButton { id: cancelRemoval; text: "Cancel"; onClicked: removeGroup.close() }
                CordsButton {
                    text: "Remove category"
                    enabled: panel.ready && panel.selected === removeGroup.target && panel.desktop.state.categoryRevision === removeGroup.revision
                    onClicked: { panel.change("remove", removeGroup.target); removeGroup.close(); }
                }
            }
        }
    }
}
