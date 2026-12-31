pragma ComponentBehavior: Bound
import Cords
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Dialogs

CordsDialog {
    id: inbox
    required property Controller desktop
    objectName: "directInbox"
    title: "Direct messages"
    width: Math.min(700, parent ? parent.width - 24 : 700)
    height: Math.min(680, parent ? parent.height - 24 : 680)
    readonly property bool filesAllowed: loaded && reachable && phase === "Ready" && !!thread?.files
    readonly property var files: loaded ? desktop.state.directDrafts || [] : []
    readonly property bool transferring: !!desktop.state.transferId && desktop.state.transferRoute === selection && desktop.state.transferServer === desktop.state.server
    readonly property string fileScope: JSON.stringify([scope, selection])
    FileDialog {
        id: filePicker
        title: "Choose encrypted attachments"
        fileMode: FileDialog.OpenFiles
        property string context: ""
        onAccepted: if (inbox.visible && inbox.filesAllowed && context === inbox.fileScope)
            inbox.desktop.stageAttachments(inbox.selection, selectedFiles)
    }
    FileDialog {
        id: fileSave
        title: "Save verified attachment"
        fileMode: FileDialog.SaveFile
        property string context: ""
        property string message: ""
        property string objectId: ""
        onAccepted: if (inbox.visible && inbox.loaded && context === inbox.fileScope)
            inbox.desktop.saveAttachment(inbox.selection, message, objectId, selectedFile)
    }
    property string target: ""
    property string selection: ""
    property string sending: ""
    property bool editing: false
    readonly property string scope: JSON.stringify([desktop.state.account, desktop.state.server])
    readonly property var threads: (desktop.state.directThreads || []).slice().sort((a,b) => Number(b.favorite) - Number(a.favorite))
    readonly property var thread: threads.find(row => row.id === selection) || null
    readonly property string phase: thread?.phase || ""
    readonly property bool loaded: !!thread && desktop.state.directFocus === selection
    readonly property string courier: thread ? originFor(thread.server) || "Original server unavailable" : desktop.state.origin || "No server selected"
    function originFor(serverId) {
        for (let i = 0; i < desktop.servers.count; ++i) {
            const row = desktop.servers.get(i);
            if (row.id === serverId) return row.origin;
        }
        return "";
    }
    readonly property bool online: !!desktop.state.connected && !!desktop.state.supportsDirect
    readonly property bool reachable: online && (!thread || thread.server === desktop.state.server)
    readonly property string summary: ({
        Incoming: "Message request · No text or files exchanged",
        Waiting: "Waiting for acceptance",
        Establish: "Accepted · Finish secure setup",
        Moving: thread?.requiredVotes ? thread.votes + " of " + thread.requiredVotes + " devices approved · Sending paused. "
            + (thread.canActivate ? "Finish or cancel this move." : thread.canCancel ? "Wait for all devices or cancel the proposal." : "Waiting for the initiator to finish or cancel.")
            : "Waiting for matching approval on this server · Sending paused",
        Joining: "Waiting for sender to finish secure setup",
        Ready: "Encrypted · " + (thread?.endpoints?.length || 0) + " devices",
        Closed: "Closed · Read only",
        Blocked: "Blocked · History hidden and activity sharing paused",
        Pending: (thread?.pendingAction ? "Unconfirmed " + thread.pendingAction : "Unconfirmed submission")
            + " · Refresh or retry on the same courier. " + (thread?.pendingAction === "activation"
                ? "This decision cannot be cancelled." : "A timeout does not cancel it.")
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
        findText.clear();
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
            if (files.length)
                desktop.sendWithAttachments(selection, sending, files.map(file => file.id));
            else desktop.directAction(selection, "send", sending);
        }
    }
    onScopeChanged: if (visible) close()
    onAboutToHide: {
        amend.close();
        confirm.close();
        filePicker.close();
        fileSave.close();
        findText.clear();
        save();
        if (desktop.state.unlocked) submit("hide");
        selection = "";
        target = "";
        sending = "";
        editing = false;
        composer.clear();
    }
    Shortcut {
        sequences: [StandardKey.Find]
        enabled: inbox.visible && inbox.loaded && findText.visible && !amend.visible && !confirm.visible && !deviceDialog.visible
        onActivated: { findText.forceActiveFocus(Qt.ShortcutFocusReason); findText.selectAll(); }
    }
    onOpened: refresh.forceActiveFocus(Qt.TabFocusReason)
    onPhaseChanged: {
        if (phase === "Blocked" || phase === "Closed") {
            amend.close();
            editing = false;
            findText.clear();
            composer.clear();
        }
    }
    Connections {
        target: inbox.desktop
        function onStateChanged() {
            if (!inbox.visible || inbox.desktop.busy) return;
            if (inbox.selection && !inbox.thread) {
                inbox.editing = false;
                composer.clear();
                findText.clear();
                inbox.selection = "";
            }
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
                visible: (inbox.loaded && inbox.phase === "Ready") || (!!inbox.desktop.state.devicePilot && inbox.online)
                enabled: !inbox.desktop.busy
                objectName: "directDevices"
                text: "Devices"
                onClicked: deviceDialog.open()
            }
            CordsButton {
                visible: inbox.loaded && inbox.phase !== "Blocked"
                text: inbox.thread?.favorite ? "Unfavorite" : "Favorite"
                help: "Keep this conversation at the top on this device."
                enabled: !inbox.desktop.busy && !inbox.editing
                onClicked: inbox.submit("favorite")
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
            text: inbox.desktop.state.directIncomplete ? "Some conversations could not be verified. Check shared membership and refresh."
                : "Pilot · Your mutual server sees participants, timing and size. Compare account fingerprints separately."
            color: inbox.desktop.state.directIncomplete ? Theme.warning : Theme.secondary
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
            model: inbox.threads.map(row => (row.favorite ? "★ " : "") + inbox.label(row.peer) + (row.unread ? " · " + row.unread + " unread" : "")
                + (row.privateActivity === "mention" ? " · Mentioned you" : row.privateActivity === "attachment" ? " · New file" : "")
                + " · " + row.phase)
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
                : !inbox.thread ? "Choose a conversation or start one from a member’s profile."
                : inbox.summary + (inbox.reachable ? "" : inbox.thread.server === inbox.desktop.state.server
                    ? " · Offline. Reconnect to check delivery." : " · Select " + inbox.courier + " to synchronize.")
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            Accessible.name: text
            Accessible.role: Accessible.StaticText
        }
        RowLayout {
            visible: inbox.loaded && inbox.thread.posts.length > 0
            CordsButton {
                text: "Older"
                visible: timeline.pages > 1
                enabled: timeline.page + 1 < timeline.pages
                onClicked: ++timeline.page
            }
            CordsLabel {
                visible: timeline.pages > 1
                text: (timeline.pages - timeline.page) + " / " + timeline.pages
            }
            CordsButton {
                text: "Newer"
                visible: timeline.pages > 1
                enabled: timeline.page > 0
                onClicked: --timeline.page
            }
            CordsField {
                id: findText
                objectName: "findDirect"
                onTextChanged: timeline.page = 0
                Layout.fillWidth: true
                maximumLength: 128
                placeholderText: "Find in this conversation on this device"
                Accessible.name: placeholderText
                Keys.onEscapePressed: clear()
            }
            CordsLabel {
                visible: !!findText.text
                text: timeline.matches.length + (timeline.matches.length === 1 ? " result" : " results")
            }
            CordsButton {
                text: "Mark as read"
                visible: !!inbox.thread?.unread
                enabled: !inbox.desktop.busy
                onClicked: inbox.submit("read")
            }
        }
        ListView {
            id: timeline
            objectName: "directHistory"
            Layout.fillHeight: true
            Layout.fillWidth: true
            clip: true
            spacing: 10
            property int page: 0
            readonly property int pages: Math.max(1, Math.ceil(matches.length / 24))
            readonly property var matches: {
                if (!inbox.loaded) return [];
                const needle = findText.text.toLowerCase().trim();
                return needle ? inbox.thread.posts.filter(post => post.body.toLowerCase().includes(needle)) : inbox.thread.posts;
            }
            model: matches.slice(Math.max(0, matches.length - 24 * (page + 1)), Math.max(0, matches.length - 24 * page))
            onPagesChanged: if (page >= pages) page = pages - 1
            Keys.onPressed: event => {
                if (event.key === Qt.Key_PageUp && page + 1 < pages) ++page;
                else if (event.key === Qt.Key_PageDown && page > 0) --page;
                else return;
                event.accepted = true;
            }
            activeFocusOnTab: true
            Accessible.name: "Conversation history, page " + (pages - page) + " of " + pages
            ScrollBar.vertical: ScrollBar {}
            delegate: Column {
                id: post
                required property var modelData
                width: timeline.width - 14
                CordsLabel {
                    text: (parent.modelData.mentioned ? "Mentioned you · " : "") + (parent.modelData.mine ? "You" : inbox.label(inbox.thread?.peer || "")) + " · " + Qt.formatDateTime(new Date(parent.modelData.timestamp * 1000), "ddd hh:mm")
                    width: parent.width
                    color: Theme.secondary
                }
                CordsLabel {
                    width: parent.width
                    visible: !!post.modelData.reply
                    text: "↳ " + post.modelData.reply
                    maximumLineCount: 1
                    elide: Text.ElideRight
                    color: Theme.secondary
                }
                CordsLabel { width: parent.width; text: post.modelData.body }
                Repeater {
                    model: post.modelData.files || []
                    delegate: ColumnLayout {
                        id: fileRow
                        required property var modelData
                        width: post.width
                        readonly property bool here: modelData.server === inbox.desktop.state.server
                        // The native picker sends octet-stream. Hints only select a
                        // viewer. Rust still verifies, bounds and inspects every byte.
                        readonly property bool audio: /\.wav$/i.test(modelData.name) || modelData.media === "audio/wav"
                        readonly property bool video: /\.(mp4|m4v|mov)$/i.test(modelData.name) || modelData.media === "video/mp4"
                        readonly property bool image: /\.(png|jpg|jpeg|gif|webp|jxl|avif|bmp)$/i.test(modelData.name)
                            || String(modelData.media || "").startsWith("image/")
                        Loader {
                            Layout.fillWidth: true
                            active: fileRow.here && inbox.filesAllowed && (fileRow.image || fileRow.video || fileRow.audio)
                            sourceComponent: MessagePreview {
                                direct: true
                                desktop: inbox.desktop
                                route: inbox.selection
                                messageId: post.modelData.id
                                objectId: fileRow.modelData.id
                                fileName: fileRow.modelData.name
                                byteCount: fileRow.modelData.size
                                audioHint: fileRow.audio
                                videoHint: fileRow.video
                                maxVisualHeight: Math.max(90, Math.min(300, timeline.height - 84))
                                inView: !!post && !!timeline && inbox.visible
                                    && post.y + post.height > timeline.contentY
                                    && post.y < timeline.contentY + timeline.height
                                onExpand: saveFile.click()
                            }
                        }
                        CordsLabel {
                            Layout.fillWidth: true
                            text: fileRow.modelData.name + " · " + fileRow.modelData.size + " bytes"
                            textFormat: Text.PlainText
                            elide: Text.ElideMiddle
                            maximumLineCount: 1
                        }
                        readonly property string origin: inbox.originFor(modelData.server)
                        CordsLabel {
                            Layout.fillWidth: true
                            visible: !fileRow.here
                            text: fileRow.origin ? "Stored on " + fileRow.origin + ". Reopen this conversation there to save, if the file and your access remain available."
                                : "Original server unavailable. This file did not move with the conversation."
                            wrapMode: Text.Wrap
                            textFormat: Text.PlainText
                        }
                        CordsButton {
                            visible: !fileRow.here && !!fileRow.origin
                            enabled: !inbox.desktop.busy && !inbox.editing && !inbox.desktop.state.transferId
                            text: "Switch to original server"
                            Accessible.description: fileRow.origin
                            onClicked: inbox.desktop.selectServer(fileRow.modelData.server)
                        }
                        CordsButton {
                            id: saveFile
                            visible: fileRow.here
                            text: "Save…"
                            enabled: fileRow.here && inbox.online && !inbox.desktop.state.transferId
                            help: "Only the original courier has this encrypted file. Select it before saving."
                            onClicked: {
                                fileSave.context = inbox.fileScope;
                                fileSave.message = post.modelData.id;
                                fileSave.objectId = fileRow.modelData.id;
                                fileSave.open();
                            }
                        }
                    }
                }
                CordsLabel {
                    width: parent.width
                    visible: text.length > 0
                    text: (post.modelData.edited ? "Edited  " : "") + post.modelData.reactions
                    color: Theme.secondary
                }
                Row {
                    spacing: 4
                    visible: inbox.thread?.actions === true && inbox.phase === "Ready"
                    enabled: inbox.reachable && !inbox.desktop.busy
                    CordsButton {
                        text: "Reply"
                        onClicked: amend.start(post.modelData, false)
                    }
                    CordsButton {
                        text: post.modelData.liked ? "Remove 👍" : "👍"
                        Accessible.name: post.modelData.liked ? "Remove thumbs up" : "React with thumbs up"
                        objectName: post.modelData.mine ? "likeOwnDirect" : "likePeerDirect"
                        onClicked: inbox.desktop.directAction(inbox.selection, "interact", JSON.stringify({
                            type: "reaction.set", target: post.modelData.id, emoji: "👍", active: !post.modelData.liked
                        }))
                    }
                    CordsButton {
                        visible: post.modelData.mine
                        text: "Edit"
                        onClicked: amend.start(post.modelData, true)
                    }
                }
            }
            property bool follow: true
            onMovementEnded: follow = atYEnd
            onCountChanged: if (count && follow) positionViewAtEnd()
            Connections {
                target: inbox
                function onSelectionChanged() { timeline.page = 0; timeline.follow = true; }
            }
        }
        RowLayout {
            visible: inbox.loaded && inbox.phase === "Ready"
            CordsButton {
                objectName: "directAttach"
                text: "Attach"
                visible: inbox.filesAllowed
                enabled: inbox.files.length < 8 && !inbox.desktop.busy && !inbox.transferring
                onClicked: { filePicker.context = inbox.fileScope; filePicker.open(); }
            }
            CordsField {
                id: composer
                Keys.onPressed: event => {
                    if (event.matches(StandardKey.Paste) && inbox.filesAllowed && !inbox.transferring && inbox.desktop.pasteImage(inbox.selection))
                        event.accepted = true;
                }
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
                enabled: inbox.loaded && inbox.phase === "Ready" && inbox.reachable && !inbox.desktop.busy && !inbox.transferring && (inbox.files.length > 0 || composer.text.trim().length > 0)
                onClicked: inbox.send()
            }
        }
        RowLayout {
            visible: inbox.files.length > 0 && !inbox.transferring
            Layout.fillWidth: true
            CordsComboBox {
                id: attachments
                Accessible.name: "Encrypted file drafts"
                Layout.fillWidth: true
                model: inbox.files
                textRole: "name"
            }
            CordsButton {
                text: "Remove file"
                enabled: attachments.currentIndex >= 0 && !inbox.desktop.busy
                onClicked: inbox.desktop.removeAttachment(inbox.selection, inbox.files[attachments.currentIndex].id)
            }
        }
        RowLayout {
            visible: inbox.transferring
            Layout.fillWidth: true
            CordsLabel {
                Layout.fillWidth: true
                text: inbox.desktop.state.transferKind + " · " + inbox.desktop.state.transferFile + "/" + inbox.desktop.state.transferFiles
                    + " · " + inbox.desktop.state.transferDone + " / " + inbox.desktop.state.transferTotal + " bytes"
            }
            CordsButton {
                text: "Cancel transfer"
                onClicked: inbox.desktop.cancelTransfer(inbox.desktop.state.transferId)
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
                text: "Resume draft"
                visible: inbox.loaded && !!inbox.thread?.amendment && inbox.phase === "Ready"
                onClicked: {
                    const data = JSON.parse(inbox.thread.amendment);
                    amend.start({id: data.target || data.reply, body: data.text}, !!data.target);
                    replacement.text = data.text;
                    mentionPeer.checked = !!data.mention;
                }
            }
            CordsButton {
                visible: inbox.loaded && !!inbox.thread?.canActivate
                text: "Finish move…"
                enabled: inbox.reachable
                onClicked: confirm.ask("activate")
            }
            CordsButton {
                visible: inbox.loaded && !!inbox.thread?.canCancel
                text: "Cancel move…"
                enabled: inbox.reachable
                onClicked: confirm.ask("withdraw")
            }
            CordsButton {
                text: "Move to selected server…"
                visible: inbox.loaded && !!inbox.thread?.canMove
                enabled: inbox.online && !inbox.editing
                onClicked: confirm.ask("move")
            }
            CordsButton {
                visible: inbox.loaded && !["Closed", "Blocked", "Pending", "Moving"].includes(inbox.phase)
                enabled: inbox.reachable
                text: inbox.phase === "Incoming" ? "Decline" : "End conversation"
                onClicked: confirm.ask("close")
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
        id: deviceDialog
        title: "Conversation devices"
        readonly property bool pilot: !!inbox.desktop.state.devicePilot && inbox.online
        readonly property bool root: !!inbox.desktop.state.rootPresent
        readonly property bool include: root && inbox.loaded && !!inbox.thread?.canLink && inbox.reachable
        readonly property bool exporting: root && linkMode.currentIndex === 3
        readonly property bool importing: !root && linkMode.currentIndex === 1
        readonly property var choices: root ? (include ? ["Authorize device", "Add to conversation", "Revoke linked device"].concat(
            inbox.thread?.moves ? ["Export enrollment evidence"] : []) : ["Authorize device"]) : ["Prepare invitation", "Prepare after a move"]
        property bool reviewing: false
        Connections {
            target: inbox
            function onScopeChanged() { deviceDialog.close(); }
            function onClosed() { deviceDialog.close(); }
        }
        onClosed: {
            deviceInput.clear();
            reviewing = false;
            if (inbox.desktop.state.linkResult && pilot) inbox.submit("clearLink");
        }
        ColumnLayout {
            width: parent.width
            CordsLabel {
                visible: inbox.loaded && inbox.phase === "Ready"
                Layout.fillWidth: true
                text: "Verified MLS devices · " + (inbox.thread?.moves || 0) + " courier changes"
            }
            CordsField {
                visible: inbox.loaded && inbox.phase === "Ready"
                Layout.fillWidth: true
                Accessible.name: "Conversation ID for the new installation"
                readOnly: true
                text: inbox.selection
            }
            CordsComboBox {
                visible: count > 0
                Layout.fillWidth: true
                Accessible.name: "Verified devices, original pair first"
                model: inbox.thread?.endpoints || []
            }
            CordsField {
                visible: deviceDialog.pilot
                Layout.fillWidth: true
                readOnly: true
                Accessible.name: "Your account ID"
                text: inbox.desktop.state.account || ""
            }
            CordsComboBox {
                id: linkMode
                visible: deviceDialog.pilot
                Layout.fillWidth: true
                Accessible.name: "Device operation"
                model: deviceDialog.choices
                onCurrentIndexChanged: {
                    deviceDialog.reviewing = false;
                    deviceInput.clear();
                    if (deviceDialog.visible && deviceDialog.pilot && inbox.desktop.state.linkResult) inbox.submit("clearLink");
                }
            }
            CordsLabel {
                visible: deviceDialog.pilot
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: deviceDialog.exporting ? "Share only with your verified device over a private path. This contains old encrypted records and reveals courier, device and file activity. It contains no history keys."
                    : deviceDialog.importing ? "Paste enrollment evidence from your original device here. Return the resulting package privately to that device."
                    : !deviceDialog.root ? "Use the conversation ID from your original device. Return the public package to that device."
                    : linkMode.currentIndex === 0 ? "Verify the full key on your own new device. Approval authorizes it for this account. Transfer the authorization privately."
                    : linkMode.currentIndex === 1 ? "Paste the package from your linked device on this server. It will receive future messages only."
                    : "Enter your linked device ID. This revokes its server access and removes it here. Other conversations need separate removal."
            }
            CordsField {
                id: deviceInput
                visible: deviceDialog.pilot
                Layout.fillWidth: true
                maximumLength: deviceDialog.importing ? 524288 : 49152
                enabled: !deviceDialog.exporting
                Accessible.name: placeholderText
                readOnly: deviceDialog.reviewing
                placeholderText: deviceDialog.exporting ? "No input needed" : deviceDialog.importing ? "Enrollment evidence" : !deviceDialog.root ? "Conversation ID" : ["Verified public key", "Device package", "Linked device ID"][linkMode.currentIndex] || ""
            }
            CordsField {
                visible: deviceDialog.pilot && !!text
                Layout.fillWidth: true
                readOnly: true
                Accessible.name: "Private transfer to your verified device"
                maximumLength: 524288
                text: inbox.desktop.state.linkResult || ""
            }
            CordsLabel {
                visible: !!text
                Layout.fillWidth: true
                color: Theme.danger
                text: inbox.desktop.state.error || ""
            }
            RowLayout {
                CordsButton {
                    visible: deviceDialog.pilot
                    enabled: !inbox.desktop.busy && (deviceDialog.exporting || !!deviceInput.text) && linkMode.currentIndex >= 0
                    text: deviceDialog.reviewing ? "Confirm" : "Review"
                    onClicked: {
                        if (!deviceDialog.reviewing) { deviceDialog.reviewing = true; return; }
                        const operation = deviceDialog.exporting ? "exportProof" : deviceDialog.importing ? "importProof" : !deviceDialog.root ? "offer" : ["certify", "include", "exclude"][linkMode.currentIndex];
                        inbox.desktop.directAction(inbox.selection, operation, deviceInput.text);
                        deviceDialog.reviewing = false;
                    }
                }
                CordsButton { text: "Done"; onClicked: deviceDialog.close() }
            }
        }
    }
    CordsDialog {
        id: amend
        property string message: ""
        property string conversation: ""
        property bool editMode: false
        title: editMode ? "Edit your message" : "Reply"
        function start(post, editingMessage) {
            conversation = inbox.selection;
            message = post.id;
            editMode = editingMessage;
            mentionPeer.checked = false;
            replacement.text = editMode ? post.body : "";
            open();
        }
        onOpened: replacement.forceActiveFocus(Qt.TabFocusReason)
        onClosed: {
            replacement.clear();
            message = "";
            conversation = "";
        }
        ColumnLayout {
            width: parent.width
            CordsCheck {
                id: mentionPeer
                visible: !amend.editMode && !!inbox.thread?.mentions
                text: "Mention the other person in this reply"
            }
            CordsField {
                id: replacement
                Layout.fillWidth: true
                Accessible.name: amend.title
                maximumLength: 4096
                onAccepted: if (applyEdit.enabled) applyEdit.click()
            }
            CordsLabel {
                Layout.fillWidth: true
                text: "This uses a separate field. Your conversation draft stays in place."
                color: Theme.secondary
            }
            RowLayout {
                CordsButton { text: "Cancel"; onClicked: amend.close() }
                CordsButton {
                    text: "Save draft"
                    enabled: !!replacement.text.trim() && inbox.loaded && !inbox.desktop.busy
                    onClicked: {
                        const data = amend.editMode
                            ? {type: "message.edit", target: amend.message, text: replacement.text}
                            : {type: "message.create", reply: amend.message, mention: mentionPeer.checked ? inbox.thread.peer : null, text: replacement.text};
                        inbox.desktop.directAction(amend.conversation, "amend", JSON.stringify(data));
                        amend.close();
                    }
                }
                CordsButton {
                    visible: !!inbox.thread?.amendment
                    text: "Discard draft"
                    onClicked: { inbox.submit("amend"); amend.close(); }
                }
                CordsButton {
                    id: applyEdit
                    primary: true
                    text: amend.editMode ? "Save edit" : "Send reply"
                    enabled: inbox.loaded && inbox.reachable && inbox.phase === "Ready"
                         && amend.conversation === inbox.selection && !inbox.desktop.busy && !!replacement.text.trim()
                    onClicked: {
                        const data = amend.editMode
                            ? {type: "message.edit", target: amend.message, text: replacement.text}
                            : {type: "message.create", reply: amend.message, mention: mentionPeer.checked ? inbox.thread.peer : null, text: replacement.text};
                        inbox.desktop.directAction(inbox.selection, "interact", JSON.stringify(data));
                        amend.close();
                    }
                }
            }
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
        title: operation === "activate" ? "Finish the move?" : operation === "withdraw" ? "Cancel this proposal?" : operation === "move" ? "Approve new courier?" : operation === "block" ? "Block this account?" : operation === "unblock" ? "Unblock this account?" : "End this conversation?"
        onOpened: cancel.forceActiveFocus(Qt.TabFocusReason)
        ColumnLayout {
            width: parent.width
            CordsLabel {
                Layout.fillWidth: true
                text: confirm.operation === "activate" ? "All devices approved. Make " + inbox.courier + " the delivery server? Once submitted this cannot be cancelled, even if the response is lost."
                    : confirm.operation === "withdraw" ? "Devices resume on the previous server only after verifying your cancellation. This destination cannot be used again for this conversation."
                    : confirm.operation === "move" ? "Move from " + inbox.courier + " to " + inbox.desktop.state.origin + "? The original initiator proposes first. Every current device must join and approve on the same server. Sending pauses until the initiator finishes or cancels. Files stay on their original server."
                    : confirm.operation === "block" ? "Hide direct history on this installation, discard the draft and stop direct delivery. All live sharing pauses while anyone is blocked. Previously delivered copies remain."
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
