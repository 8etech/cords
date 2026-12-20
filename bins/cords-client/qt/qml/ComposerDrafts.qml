import QtQml

QtObject {
    id: drafts
    property var entries: ({})
    property int revision: 0
    property var submission: null
    property var attachmentSubmission: null

    function textFor(scope) {
        return entries[scope]?.text ?? "";
    }

    function edit(scope, text, vaultRevision) {
        entries[scope] = { text: text, revision: ++revision, vaultRevision: vaultRevision ?? "" };
    }

    function restore(scope, text, vaultRevision) {
        if (!entries[scope] && vaultRevision)
            edit(scope, text, vaultRevision);
    }

    function vaultRevisionFor(scope) {
        return entries[scope]?.vaultRevision ?? "";
    }

    function begin(scope, recordedSubmission) {
        submission = { scope: scope, revision: entries[scope]?.revision, recorded: recordedSubmission };
    }

    // Return the affected scope only when its submitted version was removed.
    function reconcile(recordedSubmission, busy) {
        const pending = submission;
        if (!pending)
            return "";
        if (recordedSubmission === pending.recorded) {
            if (!busy)
                submission = null;
            return "";
        }
        submission = null;
        if (entries[pending.scope]?.revision !== pending.revision)
            return "";
        delete entries[pending.scope];
        return pending.scope;
    }

    function beginAttachment(scope, recorded) {
        attachmentSubmission = { scope: scope, revision: entries[scope]?.revision, recorded: recorded };
    }

    function reconcileAttachment(recorded, busy, uploading) {
        const pending = attachmentSubmission;
        if (!pending)
            return "";
        if (recorded === pending.recorded) {
            if (!busy && !uploading)
                attachmentSubmission = null;
            return "";
        }
        attachmentSubmission = null;
        if (entries[pending.scope]?.revision !== pending.revision)
            return "";
        delete entries[pending.scope];
        return pending.scope;
    }
}
