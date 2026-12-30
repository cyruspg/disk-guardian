/* Donation methods of the "Support" section. This is the only file to edit.
 *
 * links:   a page to give on (Ko-fi, Buy Me a Coffee, GitHub Sponsors, PayPal, a Persian gateway …)
 * wallets: a crypto address, shown with a copy button
 *
 * An entry without a url / address is not shown. When all are empty the section only lists the other
 * ways to help. On localhost the empty ones are shown as reminders. */
window.DG_SUPPORT = {
    links: [
        {name: 'Ko-fi', note: 'Card or PayPal', url: ''},
        {name: 'Buy Me a Coffee', note: 'Card', url: ''},
        {name: 'GitHub Sponsors', note: 'Once or monthly', url: ''},
    ],
    wallets: [
        {name: 'USDT', note: 'TRON network (TRC20)', address: ''},
        {name: 'Bitcoin', note: 'BTC network', address: ''},
    ],
};
