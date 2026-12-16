import { ref, onUnmounted } from 'vue'

export function useCompactTable() {
  const screen = matchMedia('(max-width: 960px)')
  const compact = ref(screen.matches)
  const resize = () => (compact.value = screen.matches)
  screen.addEventListener('change', resize)
  onUnmounted(() => screen.removeEventListener('change', resize))
  return compact
}
