import { t } from '../i18n';
import { useEffect, useRef, useState } from 'react';
import * as THREE from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { OBJLoader } from 'three/examples/jsm/loaders/OBJLoader.js';
import { STLLoader } from 'three/examples/jsm/loaders/STLLoader.js';
import { extension } from '../files';
import { Loading } from './Loading';
import type { ViewerProps } from './types';
import { useFile } from './useFile';

async function parse(data: ArrayBuffer, ext: string): Promise<THREE.Object3D> {
  const material = () => new THREE.MeshStandardMaterial({ color: 0xb8c0cc, roughness: 0.6, metalness: 0.1 });
  if (ext === 'glb' || ext === 'gltf') {
    // Only self-contained files: external .bin/textures would need other uploads, so the base path is empty.
    const gltf = await new GLTFLoader().parseAsync(data, '');
    return gltf.scene;
  }
  if (ext === 'obj') {
    const obj = new OBJLoader().parse(new TextDecoder().decode(data));
    obj.traverse((o) => {
      if ((o as THREE.Mesh).isMesh) (o as THREE.Mesh).material = material();
    });
    return obj;
  }
  const geometry = new STLLoader().parse(data);
  geometry.computeVertexNormals();
  return new THREE.Mesh(geometry, material());
}

export default function ModelViewer({ url, file }: ViewerProps) {
  const { data, progress } = useFile(url);
  const mount = useRef<HTMLDivElement>(null);
  const [error, setError] = useState<Error | null>(null);
  const [ready, setReady] = useState(false);
  const [grid, setGrid] = useState(true);
  const [wire, setWire] = useState(false);
  const scene = useRef<{ grid: THREE.GridHelper; model: THREE.Object3D; reset: () => void } | null>(null);

  useEffect(() => {
    if (!data || !mount.current) return;
    const el = mount.current;
    const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    el.appendChild(renderer.domElement);
    const world = new THREE.Scene();
    const camera = new THREE.PerspectiveCamera(45, 1, 0.01, 1000);
    world.add(new THREE.HemisphereLight(0xffffff, 0x445566, 1.6));
    const sun = new THREE.DirectionalLight(0xffffff, 2);
    sun.position.set(3, 5, 4);
    world.add(sun);
    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    let frame = 0;
    let disposed = false;

    const resize = () => {
      const { clientWidth: w, clientHeight: h } = el;
      renderer.setSize(w, h, false);
      renderer.domElement.style.width = '100%';
      renderer.domElement.style.height = '100%';
      camera.aspect = w / Math.max(1, h);
      camera.updateProjectionMatrix();
    };
    const ro = new ResizeObserver(resize);
    ro.observe(el);
    resize();

    parse(data, extension(file.name)).then(
      (model) => {
        if (disposed) return;
        // Frame the model: centre it and size the grid and camera to its bounds.
        const box = new THREE.Box3().setFromObject(model);
        const size = box.getSize(new THREE.Vector3());
        const centre = box.getCenter(new THREE.Vector3());
        const radius = Math.max(size.x, size.y, size.z, 0.001);
        model.position.sub(centre).add(new THREE.Vector3(0, size.y / 2, 0));
        world.add(model);
        const gridHelper = new THREE.GridHelper(radius * 4, 20, 0x888888, 0x444444);
        world.add(gridHelper);
        const reset = () => {
          camera.near = radius / 100;
          camera.far = radius * 100;
          camera.position.set(radius * 2, radius * 1.5, radius * 2.6);
          camera.updateProjectionMatrix();
          controls.target.set(0, size.y / 2, 0);
          controls.update();
        };
        reset();
        scene.current = { grid: gridHelper, model, reset };
        setReady(true);
      },
      (e) => !disposed && setError(e instanceof Error ? e : new Error(String(e))),
    );

    const loop = () => {
      frame = requestAnimationFrame(loop);
      controls.update();
      renderer.render(world, camera);
    };
    loop();
    return () => {
      disposed = true;
      cancelAnimationFrame(frame);
      ro.disconnect();
      controls.dispose();
      world.traverse((o) => {
        const mesh = o as THREE.Mesh;
        mesh.geometry?.dispose();
        const m = mesh.material as THREE.Material | THREE.Material[] | undefined;
        (Array.isArray(m) ? m : m ? [m] : []).forEach((x) => x.dispose());
      });
      renderer.dispose();
      el.removeChild(renderer.domElement);
    };
  }, [data, file.name]);

  useEffect(() => {
    if (scene.current) scene.current.grid.visible = grid;
  }, [grid, ready]);
  useEffect(() => {
    scene.current?.model.traverse((o) => {
      const m = (o as THREE.Mesh).material as THREE.MeshStandardMaterial | THREE.MeshStandardMaterial[] | undefined;
      (Array.isArray(m) ? m : m ? [m] : []).forEach((x) => 'wireframe' in x && (x.wireframe = wire));
    });
  }, [wire, ready]);

  if (error) throw new Error(t('viewer.modelFailed', { error: error.message }));
  return (
    <div className="model-viewer">
      <div ref={mount} className="model-canvas" data-ready={ready} />
      {!ready && <Loading {...progress} label={data ? t('viewer.preparingModel') : undefined} />}
      {ready && (
        <div className="viewer-toolbar floating">
          <button className={grid ? 'active' : ''} onClick={() => setGrid(!grid)}>
            Rejilla
          </button>
          <button className={wire ? 'active' : ''} onClick={() => setWire(!wire)}>
            Alambre
          </button>
          <button onClick={() => scene.current?.reset()}>{t('viewer.frame')}</button>
          <span className="muted small">{t('viewer.modelHint')}</span>
        </div>
      )}
    </div>
  );
}
