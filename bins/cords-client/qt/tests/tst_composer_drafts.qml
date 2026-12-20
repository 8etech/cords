import QtQuick
import QtTest
import "../qml" as Cords

TestCase {
    name: "ComposerDrafts"
    Component { id: factory; Cords.ComposerDrafts {} }
    property var drafts
    function init() { drafts = createTemporaryObject(factory, this) }

    function test_durable_handoff_only() {
        drafts.edit("alpha/route", "retain this")
        drafts.begin("alpha/route", 0)
        compare(drafts.reconcile(0, true), "")
        compare(drafts.reconcile(0, false), "")
        compare(drafts.textFor("alpha/route"), "retain this")

        drafts.begin("alpha/route", 0)
        // Ownership transfers even while transport is pending. Neither a
        // rejection nor an uncertain outcome can restore the submitted copy.
        compare(drafts.reconcile(1, true), "alpha/route")
        compare(drafts.textFor("alpha/route"), "")
        compare(drafts.reconcile(1, false), "")
        drafts.edit("alpha/route", "new message")
        compare(drafts.textFor("alpha/route"), "new message")
    }

    function test_scope_and_edit_version() {
        drafts.edit("alpha/one", "old message")
        drafts.begin("alpha/one", 4)
        drafts.edit("alpha/two", "other channel")
        drafts.edit("bravo/one", "other account")
        drafts.edit("alpha/one", "new typing")
        drafts.edit("alpha/one", "old message")
        compare(drafts.reconcile(5, true), "")
        compare(drafts.textFor("alpha/one"), "old message")
        drafts.begin("alpha/one", 5)
        compare(drafts.reconcile(6, true), "alpha/one")
        compare(drafts.textFor("alpha/one"), "")
        compare(drafts.textFor("alpha/two"), "other channel")
        compare(drafts.textFor("bravo/one"), "other account")
        const unlockedAgain = createTemporaryObject(factory, this)
        compare(unlockedAgain.textFor("alpha/two"), "")
    }

    function test_reopened_vault_draft_keeps_its_version_and_local_edits_win() {
        drafts.restore("account/server/route", "restored caption", "original revision")
        compare(drafts.vaultRevisionFor("account/server/route"), "original revision")
        drafts.edit("account/server/route", "new caption", "current revision")
        drafts.restore("account/server/route", "stale snapshot", "original revision")
        compare(drafts.textFor("account/server/route"), "new caption")
        compare(drafts.vaultRevisionFor("account/server/route"), "current revision")
        compare(drafts.textFor("another/server/route"), "")
    }

    function test_attachment_and_text_receipts_are_independent() {
        drafts.edit("alpha/one", "with attachment")
        drafts.beginAttachment("alpha/one", 0)
        compare(drafts.reconcileAttachment(0, false, true), "")
        drafts.edit("alpha/two", "unrelated text")
        drafts.begin("alpha/two", 0)
        compare(drafts.reconcile(1, true), "alpha/two")
        compare(drafts.textFor("alpha/one"), "with attachment")
        drafts.edit("alpha/one", "next draft")
        compare(drafts.reconcileAttachment(1, false, false), "")
        compare(drafts.textFor("alpha/one"), "next draft")

        drafts.beginAttachment("alpha/one", 1)
        compare(drafts.reconcileAttachment(1, false, false), "")
        compare(drafts.textFor("alpha/one"), "next draft")
        drafts.beginAttachment("alpha/one", 1)
        compare(drafts.reconcileAttachment(2, false, false), "alpha/one")
        compare(drafts.textFor("alpha/one"), "")
    }

    function test_cancelled_upload_preserves_origin_and_destination_drafts() {
        const origin = '["alpha","server","origin"]'
        const destination = '["alpha","server","destination"]'
        drafts.edit(origin, "attachment caption")
        drafts.beginAttachment(origin, 3)
        drafts.edit(destination, "draft entered while uploading")
        compare(drafts.reconcileAttachment(3, false, true), "")
        compare(drafts.reconcileAttachment(3, false, false), "")
        compare(drafts.textFor(origin), "attachment caption")
        compare(drafts.textFor(destination), "draft entered while uploading")

        drafts.beginAttachment(origin, 3)
        compare(drafts.reconcileAttachment(4, false, false), origin)
        compare(drafts.textFor(origin), "")
        compare(drafts.textFor(destination), "draft entered while uploading")
    }
}
