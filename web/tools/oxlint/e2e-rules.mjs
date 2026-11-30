// oxlint JS plugin for the e2e tests (e2e/**/*.ts). Replaces the ESLint
// no-restricted-syntax selectors. E2E tests check behaviour; copy, accessible
// names and locator text are content, so these calls are reported.
// A line that must match server-defined text disables the rule with a reason:
//   // oxlint-disable-next-line e2e/no-content-assertions -- <reason>

const CONTENT_MESSAGE =
    'Exact copy is content. Assert the state, or the server-defined value; if the text is server-defined, disable this rule on that line with the reason.';
const TEXT_MATCH_MESSAGE =
    'Text matching is content. Assert the state, or the server-defined value; use a data-testid for the element.';
const LOCATOR_MESSAGE =
    'Copy, labels and titles are content. Give the element a data-testid in the app and locate it with getByTestId.';
const ROLE_NAME_MESSAGE =
    'Accessible names are content. Give the element a data-testid in the app and locate it with getByTestId.';
const TEXT_SELECTOR_MESSAGE = 'Text selectors are content. Give the element a data-testid.';

const TEXT_ASSERTIONS = new Set(['toHaveText', 'toContainText']);
const TEXT_LOCATORS = new Set([
    'getByText',
    'getByLabel',
    'getByPlaceholder',
    'getByTitle',
    'getByAltText',
]);
const TEXT_SELECTOR = /text=|has-text|:text/;

function calleeName(node) {
    const callee = node.callee;
    if (callee.type === 'MemberExpression' && callee.property.type === 'Identifier') {
        return callee.property.name;
    }
    return null;
}

const noContentAssertions = {
    meta: {
        type: 'problem',
        docs: {
            description:
                'Disallow e2e content assertions: exact copy, text matching, content locators',
        },
        messages: {
            content: '{{message}}',
        },
    },
    create(context) {
        return {
            CallExpression(node) {
                const name = calleeName(node);
                if (!name) return;
                const first = node.arguments[0];

                if (TEXT_ASSERTIONS.has(name) && first) {
                    if (first.type === 'Literal' && first.regex) {
                        context.report({
                            node,
                            messageId: 'content',
                            data: { message: TEXT_MATCH_MESSAGE },
                        });
                    } else if (first.type === 'Literal' && first.value !== '') {
                        context.report({
                            node,
                            messageId: 'content',
                            data: { message: CONTENT_MESSAGE },
                        });
                    }
                    return;
                }
                if (TEXT_LOCATORS.has(name)) {
                    context.report({
                        node,
                        messageId: 'content',
                        data: { message: LOCATOR_MESSAGE },
                    });
                    return;
                }
                if (
                    name === 'locator' &&
                    first &&
                    first.type === 'Literal' &&
                    typeof first.value === 'string'
                ) {
                    if (TEXT_SELECTOR.test(first.value)) {
                        context.report({
                            node,
                            messageId: 'content',
                            data: { message: TEXT_SELECTOR_MESSAGE },
                        });
                    }
                }
            },
            Property(node) {
                if (node.key.type !== 'Identifier' || node.key.name !== 'name') return;
                const object = node.parent;
                if (object?.type !== 'ObjectExpression') return;
                const call = object.parent;
                if (call?.type === 'CallExpression' && calleeName(call) === 'getByRole') {
                    context.report({
                        node,
                        messageId: 'content',
                        data: { message: ROLE_NAME_MESSAGE },
                    });
                }
            },
        };
    },
};

export default {
    meta: { name: 'e2e' },
    rules: {
        'no-content-assertions': noContentAssertions,
    },
};
