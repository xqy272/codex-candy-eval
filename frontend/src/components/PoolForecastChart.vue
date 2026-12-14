<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { amount, dateTime, DAY, HOUR, type Forecast, type Point } from '../pool'

const props = defineProps<{ forecast: Forecast; now: number; hours: number; label: string }>()
const canvas = ref<HTMLCanvasElement>()
const cursor = ref<number | null>(null)
const width = ref(1)
const left = 43
const right = 17
let resize: ResizeObserver | undefined
let theme: MutationObserver | undefined
const end = computed(() => props.now + props.hours * HOUR)
const plotWidth = computed(() => Math.max(1, width.value - left - right))
const x = (at: number) => left + (at - props.now) / (end.value - props.now) * plotWidth.value

const selected = computed<Point | null>(() => {
  if (cursor.value == null) return null
  const at = cursor.value
  let previous = props.forecast.points[0]
  for (const point of props.forecast.points) {
    if (point.at <= at) { previous = point; continue }
    const fraction = (at - previous.at) / (point.at - previous.at)
    return { at, remaining: previous.remaining + fraction * (point.remaining - previous.remaining) }
  }
  return { at, remaining: previous.remaining }
})

function draw() {
  const element = canvas.value
  const context = element?.getContext('2d')
  if (!element || !context) return
  const w = element.clientWidth
  const h = element.clientHeight
  if (!w || !h) return
  width.value = w
  const scale = Math.min(devicePixelRatio || 1, 3)
  element.width = Math.round(w * scale)
  element.height = Math.round(h * scale)
  context.scale(scale, scale)
  const style = getComputedStyle(element)
  const color = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback
  const ink = color('--z-color-text-secondary', '#667085')
  const rules = color('--z-color-split', '#d9e2ec')
  const line = color('--z-color-primary', '#4169e1')
  const warning = color('--z-color-warning', '#bb630f')
  const top = 14
  const bottom = h - 35
  const values = props.forecast.points
  const high = Math.max(1, ...values.map(point => point.remaining))
  const ceiling = Math.ceil(high * 2) / 2
  const y = (remaining: number) => bottom - (bottom - top) * remaining / ceiling
  context.font = `11px ${style.fontFamily}`
  context.textBaseline = 'middle'
  context.textAlign = 'right'
  context.strokeStyle = rules
  context.fillStyle = ink
  for (const tick of [0, ceiling / 2, ceiling]) {
    context.fillText(amount(tick), left - 9, y(tick))
    context.beginPath()
    context.moveTo(left, y(tick))
    context.lineTo(w - right, y(tick))
    context.stroke()
  }

  context.fillStyle = warning
  context.globalAlpha = 0.14
  for (const gap of props.forecast.gaps) context.fillRect(x(gap.start), top, x(gap.end) - x(gap.start), bottom - top)
  context.globalAlpha = 1

  const trace = () => {
    context.moveTo(x(values[0].at), y(values[0].remaining))
    for (const point of values.slice(1)) context.lineTo(x(point.at), y(point.remaining))
  }
  context.beginPath()
  trace()
  context.lineTo(x(end.value), bottom)
  context.lineTo(left, bottom)
  context.closePath()
  const fill = context.createLinearGradient(0, top, 0, bottom)
  fill.addColorStop(0, line)
  fill.addColorStop(1, 'transparent')
  context.globalAlpha = 0.22
  context.fillStyle = fill
  context.fill()
  context.globalAlpha = 1
  context.beginPath()
  trace()
  context.strokeStyle = line
  context.lineWidth = 2
  context.setLineDash([6, 4])
  context.stroke()
  context.setLineDash([])

  context.textBaseline = 'top'
  context.fillStyle = ink
  const labels = [0, 0.5, 1]
  for (const fraction of labels) {
    context.textAlign = fraction === 0 ? 'left' : fraction === 1 ? 'right' : 'center'
    context.fillText(fraction === 0 ? '现在' : dateTime(props.now + (end.value - props.now) * fraction), left + plotWidth.value * fraction, bottom + 10)
  }
  if (selected.value) {
    const marker = x(selected.value.at)
    const height = y(selected.value.remaining)
    context.lineWidth = 1
    context.strokeStyle = ink
    context.beginPath()
    context.moveTo(marker, top)
    context.lineTo(marker, bottom)
    context.stroke()
    context.fillStyle = line
    context.beginPath()
    context.arc(marker, height, 4, 0, Math.PI * 2)
    context.fill()
  }
}

function pointAt(event: PointerEvent) {
  const element = canvas.value
  if (!element) return
  const fraction = Math.min(1, Math.max(0, (event.clientX - element.getBoundingClientRect().left - left) / plotWidth.value))
  cursor.value = Math.round(props.now + (end.value - props.now) * fraction)
}

function step(event: KeyboardEvent) {
  const unit = props.hours <= 24 ? HOUR : DAY / 2
  const at = cursor.value ?? props.now
  const next = { ArrowLeft: at - unit, ArrowRight: at + unit, Home: props.now, End: end.value }[event.key]
  if (next === undefined) return
  event.preventDefault()
  cursor.value = Math.min(end.value, Math.max(props.now, next))
}

watch(() => [props.forecast, props.now, props.hours], () => { cursor.value = null; draw() }, { flush: 'post' })
watch(cursor, draw, { flush: 'post' })
onMounted(() => {
  resize = new ResizeObserver(draw)
  if (canvas.value) resize.observe(canvas.value)
  theme = new MutationObserver(draw)
  theme.observe(document.documentElement, { attributes: true, attributeFilter: ['class', 'style', 'data-theme'] })
  draw()
})
onBeforeUnmount(() => { resize?.disconnect(); theme?.disconnect() })
</script>

<template>
  <div class="pool-chart">
    <canvas ref="canvas" tabindex="0" role="img" :aria-label="label" aria-describedby="pool-chart-controls"
      @pointermove="pointAt" @pointerdown="pointAt" @pointerleave="cursor = null" @keydown="step" @blur="cursor = null" />
    <span id="pool-chart-controls" class="pool-visually-hidden">使用左右方向键查看时间点</span>
    <output v-if="selected" class="pool-chart-value" aria-live="polite">{{ dateTime(selected.at) }} · 预计剩 {{ amount(selected.remaining) }} 份</output>
  </div>
</template>
