use approval_queue::command_center_page::CommandCenterPage;

#[test]
fn should_list_the_queue_as_the_first_page_with_its_label() {
    assert_eq!(
        CommandCenterPage::ALL.map(CommandCenterPage::label),
        ["Queue"]
    );
}
