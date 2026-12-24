"""
The daemon tier, group pictures: a picture a member gives a group, fetched by the daemon and shown on the chat's row.
"""
from daemon_steps import ARRIVAL_MS, row_titled, solid_png, wait_for_row
from harness import journey

PICTURE_ON_ROW = f'!!({row_titled("Book club")})?.closest("[data-snowdrop=conversation-row]").querySelector("img")'


@journey(backend='daemon')
def a_picture_a_member_gives_a_group_shows_on_its_row(page, world):
    """Ada, who made the group we are in, gives it a photo: the chat's row shows it in place of the initials."""
    ada = world.contact('Ada')
    world.our_profile()
    group = world.group('Book club', ada)
    page.open()
    ada.says('hi')
    wait_for_row(page, ada)
    group.says(ada, 'welcome')
    page.wait_for(f'!!({row_titled("Book club")})', ARRIVAL_MS)
    world.fake.call('group_edit', group=group.n, contact=ada.n, edit='picture', data=solid_png())
    page.wait_for(PICTURE_ON_ROW, ARRIVAL_MS)
