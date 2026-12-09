ALTER TABLE role_policy_changes DROP CONSTRAINT role_policy_changes_operation_check;
ALTER TABLE role_policy_changes ADD CONSTRAINT role_policy_changes_operation_check
    CHECK(operation IN ('initialize','put_role','delete_role','assign_role','revoke_role','reorder_roles','set_channel_override'));
