<script lang="ts">
  let { method }: { method: string } = $props();

  const known = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE'];
  let cls = $derived(
    known.includes(method.toUpperCase())
      ? `chip chip-${method.toLowerCase()}`
      : 'chip',
  );
</script>

<span class={cls}>{method}</span>
