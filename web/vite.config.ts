import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vitest/config';

export default defineConfig({
	plugins: [
		sveltekit({
			preprocess: vitePreprocess(),
			onwarn: (warning, handler) => {
				if (warning.code === 'css_unused_selector') return;
				handler(warning);
			},
			adapter: adapter({
				fallback: 'index.html'
			})
		})
	],
	server: {
		port: 3000,
		proxy: {
			'/api/v1/ws': {
				target: process.env.VITE_API_URL || 'http://localhost:8420',
				ws: true,
				changeOrigin: true
			},
			'^/api/v1/workbench/sessions/[^/]+/terminals/': {
				target: process.env.VITE_API_URL || 'http://localhost:8420',
				ws: true,
				changeOrigin: true
			},
			'/api': {
				target: process.env.VITE_API_URL || 'http://localhost:8420',
				changeOrigin: true
			}
		}
	},
	test: {
		include: ['src/**/*.{test,spec}.ts'],
		environment: 'node'
	},
	css: {
		preprocessorOptions: {
			scss: {
				loadPaths: ['src/lib'],
				additionalData: `
					@use 'styles/variables' as *;
					@use 'styles/mixins' as *;
				`
			}
		}
	}
});
