pragma ComponentBehavior: Bound
import Cords
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

CordsDialog {
    id: inbox
    required property Controller desktop
    objectName: "directInbox"
    title: "Direct messages"
    width: Math.min(700, parent ? parent.width - 24 : 700)
    height: Math.min(680, parent ? parent.height - 24 : 680)
    property string target: ""
    property string selection: ""
    property string sending: ""
    property bool editing: false
    readonly property string scope: JSON.stringify([desktop.state.account, desktop.state.server])
    readonly property var threads: desktop.state.directThreads || []
    readonly property var thread: threads.find(row => row.id === selection) || null
    readonly property string phase: thread?.phase || ""
    readonly property bool loaded: !!thread && desktop.state.directFocus === selection
    readonly property string courier: {
        if (!thread) return desktop.state.origin || "No server selected";
        for (let i = 0; i < desktop.servers.count; ++i) {
            const row = desktop.servers.get(i);
            if (row.id === thread.server) return row.origin;
        }
        return "Original server unavailable";
    }
    readonly property bool online: !!desktop.state.connected && !!desktop.state.supportsDirect
    readonly property bool reachable: online && (!thread || thread.server === desktop.state.server)
    readonly property string summary: ({
        Incoming: "Message request · No text or files exchanged",
        Waiting: "Waiting for acceptance",
        Establish: "Accepted · Finish secure setup",
        Joining: "Waiting for sender to finish secure setup",
        Ready: "Encrypted · One device each",
        Closed: "Closed · Read only",
        Blocked: "Blocked · History hidden and activity sharing paused",
        Pending: "Delivery unconfirmed · Retry the saved submission"
    })[phase] || ""
    function label(account) {
        const person = desktop.state.people?.[account];
        return (person?.name || "Account") + " · " + account.slice(0, 8);
    }
    function launch(peer) {
        target = peer;
        selection = "";
        open();
        const existing = threads.find(row => row.peer === peer);
        if (existing) choose(existing.id);
    }
    function choose(key) {
        if (editing || desktop.busy) return;
        target = "";
        selection = key;
        composer.clear();
        submit("read");
    }
    function submit(action) {
        desktop.directAction(selection, action, "");
    }
    function save() {
        if (!editing || !loaded || !desktop.state.unlocked || phase !== "Ready") return;
        desktop.directAction(selection, "draft", composer.text);
        editing = false;
    }
    function send() {
        if (sendButton.enabled) {
            sending = composer.text;
            editing = false;
            desktop.directAction(selection, "send", sending);
        }
    }
    onScopeChanged: if (visible) close()
    onAboutToHide: {
        confirm.close();
        save();
        if (desktop.state.unlocked) submit("hide");
        selection = "";
        target = "";
        sending = "";
        editing = false;
        composer.clear();
    }
    onOpened: refresh.forceActiveFocus(Qt.TabFocusReason)
    onPhaseChanged: {
        if (phase === "Blocked" || phase === "Closed") {
            editing = false;
            composer.clear();
        }
    }
    Connections {
        target: inbox.desktop
        function onStateChanged() {
            if (!inbox.visible || inbox.desktop.busy) return;
            if (inbox.target && !inbox.selection) {
                const found = inbox.threads.find(row => row.peer === inbox.target);
                if (found) {
                    inbox.target = "";
                    inbox.selection = found.id;
                }
            }
            if (inbox.loaded && inbox.phase === "Ready" && !inbox.editing) {
                if (!inbox.sending || inbox.sending === composer.text)
                    composer.text = inbox.thread.draft;
                inbox.sending = "";
            }
        }
    }
    Timer {
        id: autosave
        interval: 500
        onTriggered: inbox.save()
    }
    ColumnLayout {
        anchors.fill: parent
        spacing: 8
        RowLayout {
            CordsLabel {
                text: inbox.courier
                elide: Text.ElideMiddle
                maximumLineCount: 1
                Layout.fillWidth: true
            }
            CordsButton {
                id: refresh
                objectName: "refreshDirect"
                text: "Refresh inbox"
                help: "Check the selected server for requests and messages"
                enabled: inbox.online && !inbox.desktop.busy && !inbox.editing
                onClicked: inbox.submit("refresh")
            }
        }
        CordsLabel {
            Layout.fillWidth: true
            text: "Pilot · Refresh to check for messages. The mutual server sees participants, timing and size. Compare account fingerprints separately."
            color: Theme.secondary
        }
        CordsLabel {
            Layout.fillWidth: true
            visible: !!inbox.desktop.state.error
            text: inbox.desktop.state.error || ""
            color: Theme.danger
            Accessible.role: Accessible.AlertMessage
        }
        CordsComboBox {
            id: selector
            objectName: "directSelector"
            Layout.fillWidth: true
            enabled: count > 0 && !inbox.desktop.busy && !inbox.editing
            model: inbox.threads.map(row => inbox.label(row.peer) + (row.unread ? " · " + row.unread + " unread" : "") + " · " + row.phase)
            currentIndex: inbox.threads.findIndex(row => row.id === inbox.selection)
            displayText: currentIndex < 0 ? "Choose a conversation" : currentText
            Accessible.name: "Direct conversations"
            onActivated: index => inbox.choose(inbox.threads[index].id)
        }
        CordsField {
            Layout.fillWidth: true
            visible: text.length > 0
            text: inbox.target || inbox.thread?.peer || ""
            readOnly: true
            Accessible.name: "Account fingerprint"
        }
        CordsLabel {
            Layout.fillWidth: true
            text: inbox.target ? "Send a request without sharing a message. Only the recipient can accept."
                : !inbox.thread ? "Start from a member’s profile or refresh to check for requests."
                : inbox.summary + (inbox.reachable ? "" : " · Select the original server and reconnect for delivery.")
            Accessible.role: Accessible.StaticText
        }
        ListView {
            id: timeline
            objectName: "directHistory"
            Layout.fillHeight: true
            Layout.fillWidth: true
            clip: true
            spacing: 10
            model: inbox.loaded ? inbox.thread.posts : []
            ScrollBar.vertical: ScrollBar {}
            delegate: Column {
                required property var modelData
                width: timeline.width - 14
                CordsLabel {
                    text: (parent.modelData.mine ? "You" : inbox.label(inbox.thread?.peer || "")) + " · " + Qt.formatDateTime(new Date(parent.modelData.timestamp * 1000), "ddd hh:mm")
                    width: parent.width
                    color: Theme.secondary
                }
                CordsLabel { width: parent.width; text: parent.modelData.body }
            }
            onCountChanged: if (count) positionViewAtEnd()
        }
        RowLayout {
            visible: inbox.loaded && inbox.phase === "Ready"
            CordsField {
                id: composer
                objectName: "directComposer"
                Layout.fillWidth: true
                placeholderText: "Encrypted message"
                maximumLength: 4096
                enabled: !inbox.desktop.busy
                onAccepted: inbox.send()
                onTextEdited: { inbox.editing = true; autosave.restart(); }
            }
            CordsButton {
                id: sendButton
                objectName: "sendDirect"
                text: "Send"
                primary: true
                enabled: inbox.loaded && inbox.phase === "Ready" && inbox.reachable && !inbox.desktop.busy && composer.text.trim().length > 0
                onClicked: inbox.send()
            }
        }
        Flow {
            Layout.fillWidth: true
            spacing: 6
            enabled: !inbox.desktop.busy
            CordsButton {
                objectName: "directRequest"
                visible: !!inbox.target
                enabled: inbox.online
                text: "Send request"
                onClicked: inbox.desktop.directAction(inbox.target, "request", "")
            }
            CordsButton {
                objectName: "directAccept"
                visible: inbox.loaded && ["Incoming", "Establish", "Pending"].includes(inbox.phase) || !!inbox.thread?.pendingClose
                enabled: inbox.reachable && inbox.loaded
                text: inbox.thread?.pendingClose ? "Retry termination" : inbox.phase === "Incoming" ? "Accept" : inbox.phase === "Establish" ? "Finish setup" : "Retry"
                onClicked: inbox.submit(inbox.phase === "Incoming" ? "accept" : inbox.phase === "Establish" ? "establish" : "retry")
            }
            CordsButton {
                visible: inbox.loaded && !["Closed", "Blocked", "Pending"].includes(inbox.phase)
                enabled: inbox.reachable
                text: inbox.phase === "Incoming" ? "Decline" : "End conversation"
                onClicked: confirm.ask("close")
            }
            CordsButton {
                text: "Mark as read"
                visible: inbox.loaded && !!inbox.thread?.unread
                onClicked: inbox.submit("read")
            }
            CordsButton {
                objectName: "directBlock"
                visible: inbox.loaded
                text: inbox.phase === "Blocked" ? "Unblock" : "Block"
                onClicked: confirm.ask(inbox.phase === "Blocked" ? "unblock" : "block")
            }
            CordsButton { text: "Done"; onClicked: inbox.close() }
        }
    }
    CordsDialog {
        id: confirm
        property string operation: ""
        property string key: ""
        function ask(op) {
            operation = op;
            key = inbox.selection;
            open();
        }
        title: operation === "block" ? "Block this account?" : operation === "unblock" ? "Unblock this account?" : "End this conversation?"
        onOpened: cancel.forceActiveFocus(Qt.TabFocusReason)
        ColumnLayout {
            width: parent.width
            CordsLabel {
                Layout.fillWidth: true
                text: confirm.operation === "block" ? "Hide direct history on this installation, discard the draft and stop direct delivery. All live sharing pauses while anyone is blocked. Previously delivered copies remain."
                    : confirm.operation === "unblock" ? "Show retained history. The conversation stays closed. Previously enabled activity sharing may resume."
                    : "This permanently closes the pilot conversation. Previously delivered copies remain."
            }
            RowLayout {
                CordsButton { id: cancel; text: "Cancel"; onClicked: confirm.close() }
                CordsButton {
                    text: "Confirm"
                    destructive: true
                    enabled: inbox.loaded && confirm.key === inbox.selection && !inbox.desktop.busy
                    onClicked: { inbox.submit(confirm.operation); confirm.close(); }
                }
            }
        }
    }
}
