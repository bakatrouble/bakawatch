// SkinItemTemplate: renders a native <template> element whose .content the
// Video.js radio/chapter controllers stamp items from. Vue's renderer appends
// declarative <template> children outside .content, so the markup is injected
// via innerHTML (parsed natively, .content intact). Strings are the packaged
// skin's item templates, copied verbatim.
import { h } from 'vue'

export default {
  name: 'SkinItemTemplate',
  props: {
    html: { type: String, required: true },
  },
  setup(props: { html: string }) {
    return () => h('template', { innerHTML: props.html })
  },
}
